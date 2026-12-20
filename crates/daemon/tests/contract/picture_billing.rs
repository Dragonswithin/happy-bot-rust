//! Run the online billing path with an in-process image server. The only
//! interface in the private network is loopback. A benchmark address on that
//! interface keeps the daemon's ordinary hosted-service checks in place.
use super::{
    picture_fixture::{PNG, launch},
    turns::model_post,
    *,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::net::TcpListener;

#[test]
fn capped_online_pictures_settle_once_and_keep_unknown_charges_across_restart() {
    if std::env::var_os("HB_PICTURE_NETNS").is_none() {
        let output = Command::new("unshare")
            .args([
                "--map-root-user",
                "--net",
                "--",
                "bash",
                "-euc",
                r#"ip link set lo up
                   ip address add 198.18.0.1/32 dev lo
                   export HB_PICTURE_NETNS=1
                   exec "$1" --exact "$2" --nocapture"#,
                "_",
            ])
            .arg(std::env::current_exe().unwrap())
            .arg(thread::current().name().unwrap())
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && report.contains("1 passed"),
            "{report}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    assert_eq!(
        std::fs::read_to_string("/proc/net/dev")
            .unwrap()
            .lines()
            .skip(2)
            .filter_map(|s| s.split_once(':').map(|(i, _)| i.trim()))
            .collect::<Vec<_>>(),
        ["lo"]
    );
    let server = TcpListener::bind("198.18.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let mut d = launch(json!({}), |_| {});
    let sample = |model: &str, price: f64| {
        json!({
            "service":"openrouter","model":model,"url":url,"own_server":false,
            "api_key":"Secret-Model-Key","monthly_cap":0.2,"price":price
        })
    };
    let image = json!({"data":[{"b64_json":STANDARD.encode(PNG)}]});
    let priced = json!({"data":image["data"],"usage":{"cost":0.2}});
    let folder = d.root.path().join("data/happy-bot");
    {
        let run = |model: &str, price: f64, status: u16, response: &Value, disk_failure: bool| {
            thread::scope(|scope| {
                let job = scope.spawn(|| {
                    d.post(
                        "/pictures/test",
                        sample(model, price),
                        if status == 200 && !disk_failure {
                            200
                        } else {
                            400
                        },
                    )
                });
                let (mut peer, payload) = model_post(&server);
                assert_eq!(payload["model"], model);
                let key = format!("pictures:openrouter:{model}");
                let spend = d.get("/spend");
                assert_eq!(spend["models"][&key]["unreported_requests"], 1, "{spend}");
                let conflict = d.post("/pictures/test", sample(model, price), 400);
                assert!(
                    conflict["error"]
                        .as_str()
                        .unwrap()
                        .contains("previous request"),
                    "{conflict}"
                );
                if disk_failure {
                    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
                }
                let data = response.to_string();
                write!(peer,"HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).unwrap();
                drop(peer);
                let result = job.join().unwrap();
                if disk_failure {
                    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
                }
                result
            })
        };
        run("reported", 0., 429, &json!({}), false);
        assert_eq!(d.get("/spend")["total_cost"], 0.);
        let result = run("reported", 0., 200, &priced, false);
        assert_eq!(result["pictures"][0]["cost"], 0.2);
        let entry = d.get("/spend")["models"]["pictures:openrouter:reported"].take();
        assert_eq!(entry["pictures"], 1);
        assert_eq!(entry["cost"], 0.2);
        let over = d.post("/pictures/test", sample("reported", 0.), 400);
        assert!(
            over["error"].as_str().unwrap().contains("spending limit"),
            "{over}"
        );
        // A test can tighten the saved cap, but relaxing it takes an explicit save.
        let mut settings = d.get("/settings")["settings"].take();
        let old = settings["pictures"].clone();
        settings["pictures"] = sample("reported", 0.);
        d.save(settings, 200);
        let mut higher = sample("reported", 0.);
        higher["monthly_cap"] = json!(10);
        let blocked = d.post("/pictures/test", higher, 400);
        assert!(
            blocked["error"]
                .as_str()
                .unwrap()
                .contains("spending limit"),
            "{blocked}"
        );
        let mut settings = d.get("/settings")["settings"].take();
        settings["pictures"] = old;
        d.save(settings, 200);
        let fixed = run("fixed", 0.1, 200, &image, false);
        assert_eq!(fixed["pictures"][0]["cost"], 0.1);
        let unknown = run("missing", 0., 200, &image, false);
        assert_eq!(unknown["pictures"][0]["cost"], Value::Null);
        let failed = run("disk", 0., 200, &priced, true);
        assert!(
            failed["error"].as_str().unwrap().contains("storage"),
            "{failed}"
        );
        assert_eq!(d.get("/settings")["settings"]["pictures"]["enabled"], false);
    }
    d.stop();
    let fresh = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    for name in ["disk", "missing"] {
        let error = fresh.post("/pictures/test", sample(name, 0.), 400);
        assert!(
            error["error"].as_str().unwrap().contains("spending ledger"),
            "{error}"
        );
    }
    assert!(server.accept().is_err());
}
