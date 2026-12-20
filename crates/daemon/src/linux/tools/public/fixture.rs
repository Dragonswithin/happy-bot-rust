//! Exercise the same fetcher and parsers in debug and optimized test harnesses.
use super::super::{pages, places};
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, Uri},
    response::{Html, IntoResponse, Redirect, Response},
};
use serde_json::json;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use url::Url;

tokio::task_local!(pub(super) static ORIGIN: Url);

#[derive(Clone)]
struct Service {
    seen: Arc<Mutex<Vec<String>>>,
    port: u16,
}

async fn reply(State(service): State<Service>, uri: Uri, headers: HeaderMap) -> Response {
    let agent = headers["user-agent"].to_str().unwrap().to_ascii_lowercase();
    service.seen.lock().unwrap().push(format!("{uri} {agent}"));
    let body = match uri.path() {
        "/search" if uri.query().unwrap_or_default().contains("Zoo") => json!([
            {"lat":"52.5","lon":"13.3","display_name":"Zoo, Berlin","type":"zoo"}
        ]),
        "/search" => json!([
            {"lat":"52.52","lon":"13.40","display_name":"Town Hall, Berlin","type":"townhall"},
            {"display_name":"no coordinates"}
        ]),
        path if path.starts_with("/routed-foot/") => json!({
            "code":"Ok","routes":[{"distance":2500.0,"duration":1860.0}]
        }),
        "/v1/search" => json!({"results":[
            {"name":"Paris","admin1":"Texas","country":"United States","country_code":"US","latitude":33.66,"longitude":-95.55},
            {"name":"Paris","admin1":"Île-de-France","country":"France","country_code":"FR","latitude":48.85,"longitude":2.35}
        ]}),
        "/v1/forecast" => json!({
            "current":{"temperature_2m":5.3,"apparent_temperature":2.0,"weather_code":3,"wind_speed_10m":11.2},
            "daily":{"time":["2026-12-18"],"temperature_2m_min":[1.5],"temperature_2m_max":[6.0],
                "precipitation_probability_max":[80],"weather_code":[61],
                "sunrise":["2026-12-18T08:40"],"sunset":["2026-12-18T16:56"]}
        }),
        "/page" => {
            return Html(
                "<html><head><title>Fixture &amp; Page</title><script>x()</script></head>\
            <body><nav>menu</nav><p>Hello   world</p></body></html>",
            )
            .into_response();
        }
        "/redirect" => {
            return Redirect::temporary(&format!("http://127.0.0.2:{}/page", service.port))
                .into_response();
        }
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([("content-type", "application/json")], body.to_string()).into_response()
}

#[tokio::test]
async fn places_weather_and_pages_use_only_the_scoped_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let origin = format!("http://127.0.0.1:{port}");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let router = Router::new().fallback(reply).with_state(Service {
        port,
        seen: seen.clone(),
    });
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let url = Url::parse(&origin).unwrap();
    ORIGIN.scope(url.clone(), check(&origin)).await;
    server.abort();
    assert!(super::addresses(&url).await.is_err());
    let seen = seen.lock().unwrap();
    assert!(
        seen.iter()
            .any(|s| s.starts_with("/v1/forecast?") && s.ends_with(" happy-bot"))
    );
    assert!(
        seen.iter()
            .any(|s| s.starts_with("/search?q=Town+Hall&format=jsonv2&limit=5 happybot/1.0"))
    );
    assert_eq!(seen.iter().filter(|s| s.starts_with("/page ")).count(), 1);
    assert!(seen.iter().any(|s| s == "/page mozilla/5.0 (happy bot)"));
}

async fn check(origin: &str) {
    let weather = places::run("weather", &json!({"place":"Paris, France","days":1}))
        .await
        .unwrap();
    assert_eq!(
        weather.text,
        "Paris, Île-de-France, France: now 5.3°C (feels 2.0°C), overcast, wind 11.2 km/h\n\
         2026-12-18: 1.5–6.0°C, light rain, rain 80%, sunrise 08:40, sunset 16:56\n(Open-Meteo)"
    );
    let card = weather.card.unwrap();
    assert_eq!(card["kind"], "weather");
    assert_eq!(card["days"][0]["high"], "6.0");
    let place = places::run("find_place", &json!({"query":"Town Hall"}))
        .await
        .unwrap();
    assert_eq!(
        place.text,
        "- Town Hall, Berlin (townhall): https://www.openstreetmap.org/?mlat=52.52&mlon=13.40#map=16/52.52/13.40"
    );
    let walk = places::run(
        "directions",
        &json!({"destination":"Zoo","start":"Town Hall","mode":"walk"}),
    )
    .await
    .unwrap();
    assert_eq!(
        walk.text,
        "Walking from Town Hall, Berlin to Zoo, Berlin: 2.5 km (1.6 mi), about 31 min without traffic.\n\
         Route: https://www.openstreetmap.org/directions?engine=fossgis_osrm_foot&route=52.52%2C13.40%3B52.5%2C13.3"
    );
    let card = walk.card.unwrap();
    assert_eq!(card["mode"], "walk");
    assert_eq!(card["start"], "Town Hall");
    let page = pages::run("read_web_page", &json!({"url":format!("{origin}/page")}))
        .await
        .unwrap();
    assert_eq!(
        page,
        format!("Fixture & Page\n{origin}/page\n\nHello world")
    );
    for url in [format!("{origin}/redirect"), "http://127.0.0.1:9/".into()] {
        let error = pages::run("read_web_page", &json!({"url":url}))
            .await
            .unwrap_err();
        assert_eq!(
            error.message,
            "the page could not be fetched: The resolved address is outside the allowed network."
        );
    }
}
