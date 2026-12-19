//! Acts on one snapshot element: press its first action, replace or read its
//! text, or move the keyboard focus. Each action first checks that the node is
//! still attached and not defunct (`Error::Gone`). Password text is never read.
//! A press whose reply times out (a modal dialog opened) is reported as sent.
use super::*;

async fn alive(e: &Element) -> Outcome<Connection> {
    let (c, _) = connect().await?;
    if role(&c, &e.node).await.is_err() || has(states(&c, &e.node).await, DEFUNCT) {
        return Err(Error::Gone);
    }
    Ok(c)
}
/// Run the element's first action; a modal dialog may delay the reply.
pub(in super::super) async fn press(e: &Element) -> Outcome<String> {
    let c = alive(e).await?;
    let iface = "org.a11y.atspi.Action";
    let count = property::<i32>(&c, &e.node, iface, "NActions")
        .await
        .unwrap_or(0);
    if count == 0 {
        return Err(unavailable(format!(
            "{} \"{}\" has no action to perform",
            e.role, e.name
        )));
    }
    let action: String = call(&c, &e.node, iface, "GetName", &(0i32,))
        .await
        .unwrap_or_default();
    let action = if action.is_empty() {
        "activate".into()
    } else {
        action
    };
    match call::<_, bool>(&c, &e.node, iface, "DoAction", &(0i32,)).await {
        Ok(true) => Ok(format!("{action} done")),
        Ok(false) => Err(unavailable(format!(
            "the application refused to {action} \"{}\"",
            e.name
        ))),
        Err(error) if busy(&error) => Ok(format!(
            "{action} sent; the application is now busy, most likely showing a dialog"
        )),
        Err(error) => Err(unavailable(format!(
            "could not {action} \"{}\": {error}",
            e.name
        ))),
    }
}
/// A reply that did not arrive in time: the action most likely opened a modal dialog.
fn busy(error: &zbus::Error) -> bool {
    let text = error.to_string().to_lowercase();
    text.contains("timed out") || text.contains("timeout") || text.contains("noreply")
}
/// Replace the contents of an editable text element.
pub(in super::super) async fn set_text(e: &Element, text: &str) -> Outcome<()> {
    let c = alive(e).await?;
    if !implements(&interfaces(&c, &e.node).await, "EditableText") {
        return Err(unavailable(format!(
            "{} \"{}\" is not an editable text field",
            e.role, e.name
        )));
    }
    match call::<_, bool>(
        &c,
        &e.node,
        "org.a11y.atspi.EditableText",
        "SetTextContents",
        &(text,),
    )
    .await
    {
        Ok(true) => Ok(()),
        _ => Err(unavailable("the application refused the text")),
    }
}
/// Up to `limit` characters of an element's text; never a password's.
pub(in super::super) async fn get_text(e: &Element, limit: usize) -> Outcome<String> {
    let c = alive(e).await?;
    let role = role(&c, &e.node).await.map_err(|_| Error::Gone)?;
    if role == "password text" {
        return Err(unavailable("Password contents are private."));
    }
    let ifaces = interfaces(&c, &e.node).await;
    if role == "progress bar" {
        let v = value_of(
            &c,
            &e.node,
            false,
            &role,
            states(&c, &e.node).await,
            &ifaces,
        )
        .await;
        return Ok(if v.is_empty() { e.name.clone() } else { v });
    }
    if !implements(&ifaces, "Text") {
        return Ok(e.name.clone());
    }
    let (content, count) = read_text(&c, &e.node, limit)
        .await
        .map_err(|_| Error::Gone)?;
    Ok(if count > limit {
        format!("{content}\n[{} more characters]", count - limit)
    } else {
        content
    })
}
pub(in super::super) async fn grab_focus(c: &Connection, node: &Node) -> bool {
    call::<_, bool>(c, node, "org.a11y.atspi.Component", "GrabFocus", &())
        .await
        .unwrap_or(false)
}
