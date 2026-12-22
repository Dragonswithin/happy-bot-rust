//! Per-account CalDAV and CardDAV. Resolve hrefs against the response URL,
//! but never send a password, query or mutation to a different origin.
use super::{Fault, Result, Value, format, json};
use crate::session::{network, store};
use happy_bot_core::schema::Dav;
use reqwest::{Client, Method};
use roxmltree::{Document, Node, ParsingOptions};
use std::{path::Path, time::Duration};
use url::Url;

const DAV: &str = "DAV:";
const CAL: &str = "urn:ietf:params:xml:ns:caldav";
const CARD: &str = "urn:ietf:params:xml:ns:carddav";
const LIMIT: usize = 8 * 1024 * 1024;

pub(super) struct Server<'a> {
    account: &'a Dav,
    endpoint: Url,
    client: Client,
}
struct Reply {
    url: Url,
    body: String,
    etag: String,
}
fn invalid() -> Fault {
    Fault::invalid("Choose a resource on the configured calendar server.")
}
fn protocol() -> Fault {
    Fault::new(
        "unreachable",
        "The calendar server did not return a valid DAV response.",
    )
}
fn child_text<'a>(node: Node<'a, '_>, ns: &str, tag: &str) -> &'a str {
    node.descendants()
        .find(|n| n.has_tag_name((ns, tag)))
        .and_then(|n| n.text())
        .unwrap_or_default()
        .trim()
}
fn href(node: Node<'_, '_>, base: &Url) -> Result<Url> {
    let value = node
        .children()
        .find(|n| n.has_tag_name((DAV, "href")))
        .and_then(|n| n.text())
        .ok_or_else(protocol)?;
    resolve(base, value.trim())
}
fn resolve(base: &Url, address: &str) -> Result<Url> {
    if address.is_empty() || address.contains('\\') || address.chars().any(char::is_control) {
        return Err(invalid());
    }
    let url = base.join(address).map_err(|_| invalid())?;
    if url.origin() != base.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    Ok(url)
}
#[derive(serde::Serialize)]
struct Collection {
    name: String,
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    events: Option<bool>,
}

fn collection(
    node: Node<'_, '_>,
    base: &Url,
    home: &Url,
    resource: (&str, &str),
) -> Result<Option<Collection>> {
    if !node.descendants().any(|item| item.has_tag_name(resource)) {
        return Ok(None);
    }
    let address = href(node, base)?;
    if address.path().trim_end_matches('/') == home.path().trim_end_matches('/') {
        return Ok(None);
    }
    let display = child_text(node, DAV, "displayname");
    let name = if display.is_empty() {
        address.as_str()
    } else {
        display
    };
    // An omitted supported-component set means the calendar can accept events.
    let events = (resource.0 == CAL).then(|| {
        let mut components = node
            .descendants()
            .filter(|item| item.has_tag_name((CAL, "comp")))
            .filter_map(|item| item.attribute("name"))
            .peekable();
        components.peek().is_none() || components.any(|name| name == "VEVENT")
    });
    Ok(Some(Collection {
        name: name.to_owned(),
        url: address.into(),
        events,
    }))
}

impl Reply {
    fn entries<T>(&self, mut map: impl FnMut(Node<'_, '_>) -> Result<Option<T>>) -> Result<Vec<T>> {
        let doc = Document::parse_with_options(
            &self.body,
            ParsingOptions {
                allow_dtd: false,
                nodes_limit: 150000,
                ..Default::default()
            },
        )
        .map_err(|_| protocol())?;
        if !doc.root_element().has_tag_name((DAV, "multistatus")) {
            return Err(protocol());
        }
        let mut out = Vec::new();
        for row in doc
            .root_element()
            .children()
            .filter(|n| n.has_tag_name((DAV, "response")))
        {
            if let Some(item) = map(row)? {
                out.push(item)
            }
        }
        Ok(out)
    }
}
impl<'a> Server<'a> {
    pub fn new(account: &'a Dav, offline: bool) -> Result<Self> {
        if account.url.is_empty() || account.user.is_empty() || account.password.is_empty() {
            return Err(Fault::new(
                "not_configured",
                "Choose a server, user name and app password.",
            ));
        }
        let endpoint = network::endpoint(&account.url)?;
        let local = happy_bot_core::loopback(&account.url);
        if !local && offline {
            return Err(Fault::new(
                "local_only",
                "Local Only blocks this calendar server.",
            ));
        }
        let lan = match endpoint.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_private() || ip.is_link_local(),
            Some(url::Host::Ipv6(ip)) => ip.is_unique_local() || ip.is_unicast_link_local(),
            _ => false,
        };
        if !local && !lan && endpoint.scheme() != "https" {
            return Err(Fault::invalid("Use HTTPS for a remote calendar account."));
        }
        if account.user.contains(':')
            || account.user.chars().any(char::is_control)
            || account.password.chars().any(char::is_control)
        {
            return Err(Fault::invalid("Check the calendar login."));
        }
        let certs = if account.certificate.is_empty() {
            None
        } else {
            let bad = || Fault::invalid("The saved calendar certificate could not be read.");
            let bytes = store::bytes(Path::new(&account.certificate), 1024 * 1024)
                .map_err(|_| bad())?
                .ok_or_else(bad)?;
            let roots = reqwest::Certificate::from_pem_bundle(&bytes).map_err(|_| bad())?;
            if roots.is_empty() {
                return Err(bad());
            }
            Some(roots)
        };
        let client = network::client_with_roots(&endpoint, Duration::from_secs(24), certs)?;
        Ok(Self {
            account,
            endpoint,
            client,
        })
    }
    async fn request(
        &self,
        method: &str,
        mut url: Url,
        body: &str,
        depth: Option<&str>,
        condition: Option<(&str, &str)>,
    ) -> Result<Reply> {
        if url.origin() != self.endpoint.origin() {
            return Err(invalid());
        }
        for _ in 0..5 {
            let mut req = self
                .client
                .request(
                    Method::from_bytes(method.as_bytes()).map_err(|_| invalid())?,
                    url.clone(),
                )
                .basic_auth(&self.account.user, Some(&self.account.password))
                .header("User-Agent", "Happy Bot");
            if let Some(depth) = depth {
                req = req.header("Depth", depth)
            }
            if let Some((key, v)) = condition {
                req = req.header(key, v)
            }
            if !body.is_empty() {
                req = req
                    .header(
                        "Content-Type",
                        if method == "PUT" {
                            "text/calendar; charset=utf-8"
                        } else {
                            "application/xml; charset=utf-8"
                        },
                    )
                    .body(body.to_owned());
            }
            let response = req.send().await.map_err(network::unreachable)?;
            if response.status().is_redirection() && matches!(method, "PROPFIND" | "REPORT") {
                let location = response
                    .headers()
                    .get("Location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(protocol)?;
                url = resolve(&url, location)?;
                continue;
            }
            match response.status().as_u16() {
                200..=299 => (),
                401 | 403 => {
                    return Err(Fault::denied(
                        "The server rejected the account or permission.",
                    ));
                }
                409 | 412 => {
                    return Err(Fault::new(
                        "conflict",
                        "The event changed on the server. Read it again.",
                    ));
                }
                404 => return Err(Fault::missing("The calendar or event is unavailable.")),
                _ => return Err(protocol()),
            }
            let etag = response
                .headers()
                .get("ETag")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            let body =
                String::from_utf8(network::read(response, LIMIT).await?).map_err(|_| protocol())?;
            return Ok(Reply { url, body, etag });
        }
        Err(protocol())
    }
    async fn properties(&self, url: Url, tag: &str, depth: &str) -> Result<Reply> {
        let body = format!(
            r#"<d:propfind xmlns:d="DAV:" xmlns:c="{CAL}" xmlns:card="{CARD}"><d:prop>{tag}</d:prop></d:propfind>"#
        );
        self.request("PROPFIND", url, &body, Some(depth), None)
            .await
    }
    async fn property_href(&self, url: Url, ns: &str, tag: &str) -> Result<Url> {
        let prefix = match ns {
            CAL => "c",
            CARD => "card",
            _ => "d",
        };
        let reply = self
            .properties(url, &format!("<{prefix}:{tag}/>"), "0")
            .await?;
        reply
            .entries(|n| {
                n.descendants()
                    .find(|v| v.has_tag_name((ns, tag)))
                    .map(|p| href(p, &reply.url))
                    .transpose()
            })?
            .into_iter()
            .next()
            .ok_or_else(protocol)
    }
    async fn collections(&self, cards: bool) -> Result<Vec<Collection>> {
        let (kind, ns, property, tag) = if cards {
            ("carddav", CARD, "addressbook-home-set", "addressbook")
        } else {
            ("caldav", CAL, "calendar-home-set", "calendar")
        };
        let start = resolve(&self.endpoint, &format!("/.well-known/{kind}"))?;
        let principal = match self
            .property_href(start, DAV, "current-user-principal")
            .await
        {
            Ok(url) => url,
            Err(e) if matches!(e.code, "denied" | "invalid") => return Err(e),
            Err(_) => {
                self.property_href(self.endpoint.clone(), DAV, "current-user-principal")
                    .await?
            }
        };
        let home = self.property_href(principal, ns, property).await?;
        let reply = self
            .properties(
                home.clone(),
                "<d:displayname/><d:resourcetype/><c:supported-calendar-component-set/>",
                "1",
            )
            .await?;
        reply.entries(|node| collection(node, &reply.url, &home, (ns, tag)))
    }
    pub async fn discover(&self) -> Result {
        let calendars = self.collections(false).await?;
        let books = match self.collections(true).await {
            Ok(v) => v,
            Err(e) if matches!(e.code, "denied" | "invalid") => return Err(e),
            Err(_) => vec![],
        };
        Ok(json!({"ok":true,"calendars":calendars,"address_books":books}))
    }
    async fn selected(&self, cards: bool) -> Result<Vec<Url>> {
        let chosen = if cards {
            &self.account.address_books
        } else {
            &self.account.calendars
        };
        let items = if chosen.is_empty() {
            self.collections(cards)
                .await?
                .into_iter()
                .filter(|item| item.events.unwrap_or(true))
                .map(|item| item.url)
                .collect()
        } else {
            chosen.clone()
        };
        if items.len() > 50 {
            return Err(Fault::invalid("Choose up to 50 calendar collections."));
        }
        items.iter().map(|s| resolve(&self.endpoint, s)).collect()
    }
    pub async fn events(
        &self,
        from: chrono::DateTime<chrono::Utc>,
        until: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<Value>> {
        let span = format!(
            r#"start="{}" end="{}""#,
            format::stamp(from),
            format::stamp(until)
        );
        let body = format!(
            r#"<c:calendar-query xmlns:d="DAV:" xmlns:c="{CAL}"><d:prop><d:getetag/><c:calendar-data><c:expand {span}/></c:calendar-data></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"><c:time-range {span}/></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#
        );
        let mut rows = Vec::new();
        for calendar in self.selected(false).await? {
            let reply = self
                .request("REPORT", calendar, &body, Some("1"), None)
                .await?;
            for mut batch in reply.entries(|row| {
                let path = href(row, &reply.url)?;
                let text = child_text(row, CAL, "calendar-data");
                Ok(Some(format::events(text, path.path())))
            })? {
                rows.append(&mut batch);
                if rows.len() > 5000 {
                    return Err(Fault::invalid("Choose a shorter calendar interval."));
                }
            }
        }
        rows.sort_by_key(|v| v["start"].as_str().unwrap_or_default().to_owned());
        Ok(rows)
    }
    pub async fn contacts(&self, words: &str) -> Result<Vec<Value>> {
        let words = words.trim();
        if words.is_empty() || words.chars().count() > 100 || words.chars().any(char::is_control) {
            return Err(Fault::invalid(
                "Enter a contact name, address or number up to 100 characters.",
            ));
        }
        let needle = words
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let fields=["FN","EMAIL","TEL","NICKNAME","ORG"].map(|name|format!(r#"<card:prop-filter name="{name}"><card:text-match collation="i;unicode-casemap" match-type="contains">{needle}</card:text-match></card:prop-filter>"#)).join("");
        let body = format!(
            r#"<card:addressbook-query xmlns:d="DAV:" xmlns:card="{CARD}"><d:prop><d:getetag/><card:address-data/></d:prop><card:filter test="anyof">{fields}</card:filter></card:addressbook-query>"#
        );
        let mut out = Vec::new();
        for book in self.selected(true).await? {
            let reply = self.request("REPORT", book, &body, Some("1"), None).await?;
            for mut batch in reply.entries(|row| {
                Ok(Some(format::contacts(child_text(
                    row,
                    CARD,
                    "address-data",
                ))))
            })? {
                out.append(&mut batch);
                if out.len() >= 100 {
                    out.truncate(100);
                    return Ok(out);
                }
            }
        }
        Ok(out)
    }
    pub async fn modify(&self, name: &str, args: &Value) -> Result<String> {
        let calendars = self.selected(false).await?;
        if name == "add_event" {
            let selected = self.account.default_calendar.as_str();
            let calendar = calendars
                .iter()
                .find(|u| selected.is_empty() || u.as_str() == selected)
                .ok_or_else(|| Fault::invalid("Choose an event calendar."))?;
            let uid = store::random_id()?;
            let target = resolve(
                calendar,
                &format!("{}/{}.ics", calendar.path().trim_end_matches('/'), uid),
            )?;
            let body = format::update(args, None, &format!("{uid}@happy-bot"))?;
            self.request(
                "PUT",
                target.clone(),
                &body,
                None,
                Some(("If-None-Match", "*")),
            )
            .await?;
            return Ok(format!(
                "Added {}",
                json!(format::events(&body, target.path()))
            ));
        }
        let id = args["id"]
            .as_str()
            .filter(|s| s.starts_with('/') && !s.starts_with("//") && !s.contains(['?', '#']))
            .ok_or_else(invalid)?;
        let target = resolve(&self.endpoint, id)?;
        let parent = target.path().rsplit_once('/').map(|(p, _)| p);
        if target.path() != id
            || target.path().ends_with('/')
            || !calendars
                .iter()
                .any(|c| Some(c.path().trim_end_matches('/')) == parent)
        {
            return Err(invalid());
        }
        let source = self.request("GET", target.clone(), "", None, None).await?;
        if source.etag.is_empty() || source.etag.starts_with("W/") {
            return Err(Fault::failed(
                "The server did not provide a revision for this event.",
            ));
        }
        let old = format::editable(&source.body)?;
        let cond = Some(("If-Match", source.etag.as_str()));
        if name == "delete_event" {
            self.request("DELETE", target, "", None, cond).await?;
            return Ok(format!("Deleted {}.", old.title));
        }
        let body = format::update(args, Some(&old), &old.uid)?;
        self.request("PUT", target, &body, None, cond).await?;
        Ok(format!("Changed {}", json!(format::events(&body, id))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_origin_changes_and_untrusted_dtd() {
        let base = Url::parse("https://dav.example.invalid/a").unwrap();
        assert_eq!(resolve(&base, "/new").unwrap().path(), "/new");
        for target in [
            "//other.invalid/foo",
            "https://dav.example.invalid:8000",
            "http://dav.example.invalid",
            "https://person@dav.example.invalid",
        ] {
            assert!(resolve(&base, target).is_err())
        }
        let reply=Reply{url:base,body:"<!DOCTYPE multistatus [<!ENTITY external 'test'>]><multistatus xmlns='DAV:'>&external;</multistatus>".into(),etag:String::new()};
        assert!(reply.entries::<()>(|_| Ok(None)).is_err())
    }
}
