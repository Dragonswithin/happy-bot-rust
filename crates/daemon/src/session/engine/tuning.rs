//! User-requested benchmarks use synthetic prompts exclusively on the managed
//! local engine. Keep the least busy configuration within 5% of the best time.
use super::super::{jobs::Work, models::installed};
use super::{
    CHAT, Fault, Input, Result, Session, managed, network, options, origin, overrides, owned,
    query, reload, settings_path, store,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) fn environment(threads: u64, vulkan: bool) -> String {
    let mut text = String::new();
    if threads > 0 {
        text.push_str(&format!("Environment=LLAMA_ARG_THREADS={threads}\n"))
    }
    if vulkan {
        text.push_str("Environment=OLLAMA_VULKAN=1\nEnvironment=OLLAMA_LLM_LIBRARY=vulkan\nEnvironment=OLLAMA_IGPU_ENABLE=1\n")
    } else if threads > 0 {
        text.push_str("Environment=OLLAMA_VULKAN=0\nEnvironment=OLLAMA_LLM_LIBRARY=\nEnvironment=OLLAMA_IGPU_ENABLE=0\n")
    }
    text
}
fn backends(unit: &str) -> Vec<&'static str> {
    let mut list = vec![""];
    if let Some(path) = managed::setting(unit, "ExecStart")
        .and_then(|v| v.strip_suffix(" serve"))
        .and_then(|path| {
            Path::new(path.trim_matches(['"', 39u8 as char]))
                .parent()?
                .parent()
        })
    {
        let lib = path.join("lib/ollama");
        if lib.join("vulkan").is_dir()
            && fs::read_dir(lib)
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("rocm"))
        {
            list.push("vulkan")
        }
    }
    list
}
fn candidates(n: u64) -> Vec<u64> {
    std::iter::successors(Some((n / 2).max(1)), |i| (*i > 1).then_some(*i / 2)).collect()
}
fn select(rows: &[Value]) -> Option<&Value> {
    let time = |v: &Value| {
        2000. / v["read_per_second"].as_f64().unwrap_or(0.)
            + 200. / v["write_per_second"].as_f64().unwrap_or(0.)
    };
    let low = rows.iter().map(time).reduce(f64::min)?;
    rows.iter()
        .filter(|v| time(v) <= low * 1.05)
        .min_by_key(|v| {
            (
                v["cpu_percent"].as_u64().unwrap_or(u64::MAX),
                v["threads"].as_u64(),
            )
        })
}
fn cpu(root: &Path) -> Option<(u32, f64)> {
    let clk = rustix::param::clock_ticks_per_second() as f64;
    let text = root.to_str()?;
    fs::read_dir("/proc")
        .ok()?
        .flatten()
        .filter_map(|e| {
            let pid = e.file_name().to_str()?.parse::<u32>().ok()?;
            let name = fs::read_to_string(e.path().join("comm")).ok()?;
            if !matches!(name.trim(), "llama-server" | "ollama") {
                return None;
            }
            let args = store::bytes(&e.path().join("cmdline"), 1024 * 1024).ok()??;
            if !String::from_utf8_lossy(&args).contains(text) {
                return None;
            }
            let stat = fs::read_to_string(e.path().join("stat")).ok()?;
            let mut columns = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
            Some((
                pid,
                (columns.next()?.parse::<f64>().ok()? + columns.next()?.parse::<f64>().ok()?) / clk,
            ))
        })
        .max_by_key(|a| a.0)
}
fn idle(s: &Session) -> Result<()> {
    if s.archive.busy() {
        return Err(Fault::new(
            "busy",
            "Tuning stopped because chat is busy. Try again when it is idle.",
        ));
    }
    Ok(())
}
fn invalid() -> Fault {
    Fault::failed("The local chat engine could not complete its speed test.")
}
async fn generate(s: &Session, addr: &str, model: &str, prompt: &str, options: Value) -> Result {
    idle(s)?;
    let url = network::endpoint(&format!("{addr}/api/generate"))?;
    let client = network::client(&url, Duration::from_secs(600))?;
    let body =
        json!({"model":model,"stream":false,"think":false,"prompt":prompt,"options":options});
    tokio::select! {
      result=async{
        let reply=client.post(url).json(&body).send().await.map_err(network::unreachable)?;
        serde_json::from_slice(&network::read(reply,1024*1024).await?).map_err(|_|invalid())
      }=>result,
      e=async{loop{tokio::time::sleep(Duration::from_millis(250)).await;if let Err(e)=idle(s){break e}}}=>Err(e)
    }
}
fn speed(v: &Value, key: &str) -> Result<f64> {
    let count = v[format!("{key}_count")].as_f64().ok_or_else(invalid)?;
    let duration = v[format!("{key}_duration")].as_f64().ok_or_else(invalid)?;
    if count <= 0. || duration <= 0. {
        return Err(invalid());
    }
    Ok(count * 1e9 / duration)
}
async fn measure(
    s: &Session,
    addr: &str,
    model: &str,
    backend: &str,
    threads: u64,
) -> Result<Option<Value>> {
    let params = |n| json!({"num_thread":threads,"num_predict":n,"temperature":0,"seed":1});
    generate(s, addr, model, "hi", params(1)).await?;
    if !backend.is_empty() {
        let info = query(addr, "/api/ps", None).await?;
        if info["models"].as_array().is_none_or(|list| {
            list.is_empty()
                || list.iter().any(|m| {
                    m["size_vram"].as_f64().unwrap_or(0.) < 0.98 * m["size"].as_f64().unwrap_or(1.)
                })
        }) {
            return Ok(None);
        }
    }
    let items = (0..130)
        .map(|i| {
            format!(
                "item number {i} is a {} box",
                ["red", "blue", "green"][i % 3]
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut best = Value::Null;
    let location = installed::root(&s.settings().value);
    for _ in 0..2 {
        let prompt = format!(
            "Run {}. Here is a list of items: {items}. Now write a short story about a robot who sorts them.",
            store::random_id()?
        );
        let first = cpu(&location);
        let start = Instant::now();
        let reply = generate(s, addr, model, &prompt, params(64)).await?;
        let elapsed = start.elapsed().as_secs_f64().max(0.001);
        let load = first
            .zip(cpu(&location))
            .filter(|(a, b)| a.0 == b.0)
            .map(|(a, b)| ((b.1 - a.1) * 100. / elapsed).round() as u64);
        let write = speed(&reply, "eval")?;
        if write > best["write_per_second"].as_f64().unwrap_or(0.) {
            best = json!({"threads":threads,"backend":backend,"cpu_percent":load,"write_per_second":write,"read_per_second":speed(&reply,"prompt_eval")?})
        }
    }
    Ok(Some(best))
}
fn current(shown: &Value) -> Option<u64> {
    shown["parameters"].as_str()?.lines().find_map(|l| {
        let mut fields = l.split_whitespace();
        if fields.next()? == "draft_num_predict" {
            fields.next()?.parse().ok()
        } else {
            None
        }
    })
}
async fn draft(s: &Session, job: &Work, addr: &str, model: &str) -> Result {
    let shown = query(addr, "/api/show", Some(json!({"model":model}))).await?;
    let old = current(&shown);
    if old.is_none()
        && !shown["model_info"].as_object().is_some_and(|m| {
            m.iter().any(|(k, v)| {
                k.ends_with("nextn_predict_layers") && v.as_u64().is_some_and(|n| n > 0)
            })
        })
    {
        return Ok(Value::Null);
    }
    let mut rates = Vec::new();
    let mut best = 0f64;
    for n in 0..=4 {
        job.progress(&format!("Measuring {n} draft tokens"), n, 5)?;
        let (mut count, mut elapsed) = (0., 0.);
        for prompt in [
            "Explain how rainbows form to a visitor.",
            "Write a short story about an escaped robot.",
            "Give step by step instructions for cooking rice.",
        ] {
            let reply = generate(
                s,
                addr,
                model,
                prompt,
                json!({"temperature":0.7,"seed":1,"draft_num_predict":n,"num_predict":160}),
            )
            .await?;
            speed(&reply, "eval")?;
            count += reply["eval_count"].as_f64().unwrap();
            elapsed += reply["eval_duration"].as_f64().unwrap();
        }
        let rate = count * 1e9 / elapsed;
        best = best.max(rate);
        rates.push(json!({"length":n,"write_per_second":rate}))
    }
    let length = rates
        .iter()
        .position(|v| {
            v["write_per_second"]
                .as_f64()
                .is_some_and(|x| x >= best * 0.98)
        })
        .ok_or_else(invalid)? as u64;
    if old != Some(length) {
        idle(s)?;
        let v=query(addr,"/api/create",Some(json!({"model":model,"from":model,"parameters":{"draft_num_predict":length},"stream":false}))).await?;
        if v["status"] != "success" {
            return Err(invalid());
        }
    }
    Ok(json!({"length":length,"previous":old,"results":rates}))
}

/// Python's `round`: halves go to the even neighbour.
fn round_even(x: f64) -> i64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && (r as i64) % 2 != 0 {
        (r - x.signum()) as i64
    } else {
        r as i64
    }
}
/// Python's `{:g}`: six significant digits without trailing zeros.
fn general(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return if x == 0.0 { "0".into() } else { x.to_string() };
    }
    let exp = x.abs().log10().floor() as i32;
    if !(-4..6).contains(&exp) {
        let text = format!("{:.5e}", x);
        let (mantissa, power) = text.split_once('e').unwrap_or((&text, "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let power: i32 = power.parse().unwrap_or(0);
        return format!(
            "{mantissa}e{}{:02}",
            if power < 0 { '-' } else { '+' },
            power.abs()
        );
    }
    let decimals = (5 - exp).max(0) as usize;
    let text = format!("{:.*}", decimals, x);
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').into()
    } else {
        text
    }
}
/// The engine sentence of the reference `engine_tuning._engine_summary`.
fn engine_summary(v: &Value) -> String {
    let results: Vec<&Value> = v["results"].as_array().into_iter().flatten().collect();
    let backend = v["backend"].as_str().unwrap_or_default();
    let item_backend = |item: &Value| item["backend"].as_str().unwrap_or_default().to_owned();
    let chosen = results
        .iter()
        .position(|item| item["threads"] == v["threads"] && item_backend(item) == backend);
    let own: Vec<usize> = (0..results.len())
        .filter(|&i| item_backend(results[i]).is_empty())
        .collect();
    let own = if own.is_empty() {
        (0..results.len()).collect()
    } else {
        own
    };
    // Python's max keeps the first of equal maxima.
    let untuned = own
        .iter()
        .copied()
        .fold(None::<usize>, |best, i| match best {
            Some(b) if results[b]["threads"].as_f64() >= results[i]["threads"].as_f64() => Some(b),
            _ => Some(i),
        });
    let driver = if backend == "vulkan" {
        "Vulkan"
    } else {
        "the graphics driver it came with"
    };
    let text = format!(
        "The engine runs on {driver} with {} of this computer's {} CPU threads",
        v["threads"], v["cpu_threads"]
    );
    if let (Some(c), Some(u)) = (chosen, untuned)
        && c != u
        && let (Some(mine), Some(base)) = (
            results[c]["cpu_percent"].as_f64(),
            results[u]["cpu_percent"].as_f64(),
        )
        && base != 0.0
    {
        let saved = round_even(100.0 * (1.0 - mine / base));
        if saved > 0 {
            return format!("{text}: about as fast as before tuning, with {saved}% less CPU.");
        }
    }
    format!("{text}, the best it measured.")
}
/// The drafting sentence of the reference `draft_tuning.summary`.
fn draft_summary(d: &Value) -> String {
    let rate = |length: &Value| {
        d["results"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| &item["length"] == length)
            .and_then(|item| item["write_per_second"].as_f64())
    };
    let length = d["length"].as_u64().unwrap_or_default();
    let chosen = rate(&d["length"]).unwrap_or_default();
    let mut text = if length == 0 {
        "Drafting ahead is off, the fastest here".to_owned()
    } else {
        format!(
            "It drafts {length} token{} ahead ({} tokens a second)",
            if length > 1 { "s" } else { "" },
            general(chosen)
        )
    };
    if let Some(previous) = d["previous"].as_u64()
        && previous != length
        && let Some(before) = rate(&d["previous"]).filter(|r| *r != 0.0)
    {
        let faster = round_even(100.0 * (chosen / before - 1.0));
        if faster > 0 {
            text.push_str(&format!(
                ", {faster}% faster than the model's own setting of {previous}"
            ));
        }
    }
    text + "."
}
/// What the last tuning chose, worded as the reference `engine_tuning.summary`.
pub(super) fn describe(v: &Value) -> String {
    let mut parts = vec![];
    if v["results"].as_array().is_some_and(|r| !r.is_empty()) {
        parts.push(engine_summary(v));
    }
    if v["draft"].is_object() && v["draft"]["length"].is_u64() {
        parts.push(draft_summary(&v["draft"]));
    }
    if parts.is_empty() {
        "This computer has too few CPU threads to tune.".into()
    } else {
        parts.join(" ")
    }
}
/// The last tuning record (`tuning.json` beside the engine), or null.
pub(super) fn record(s: &Session) -> Value {
    let path = installed::root(&s.settings().value).join("tuning.json");
    store::json(&path, Value::Null).unwrap_or_default()
}
pub(super) fn summary(s: &Session) -> String {
    let found = record(s);
    if found.is_object() {
        describe(&found)
    } else {
        String::new()
    }
}
fn config(unit: &str, old: &str, backend: &str, threads: u64) -> Result<String> {
    let mut opts = options(&format!("{unit}\n{old}"));
    opts["backend"] = backend.into();
    opts["threads"] = threads.into();
    let patch = json!({"context":opts["current"]});
    super::drop_in(opts, &patch)
}
async fn set(addr: &str, d: &str) -> Result<()> {
    let path = settings_path();
    if d.is_empty() {
        if path.exists() {
            fs::remove_file(path).map_err(|_| store::storage())?;
        }
    } else {
        store::replace(&path, d.as_bytes())?;
    }
    reload(addr, true).await
}
async fn run(s: &Session, job: &Work) -> Result {
    let (addr, unit) = owned()?;
    let snapshot = s.settings();
    let c = &snapshot.value;
    let name = c
        .ranked()
        .into_iter()
        .find(|&n| origin(&c.models[n].base_url).as_ref() == Some(&addr))
        .ok_or_else(|| Fault::invalid("Add a model on Happy Bot’s own local engine first."))?;
    let model = &c.models[name].model;
    let n = std::thread::available_parallelism().map_or(1, usize::from) as u64;
    let counts = candidates(n);
    let drivers = backends(&unit);
    let total = (counts.len() * drivers.len()) as u64;
    let root = installed::root(c);
    idle(s)?;
    managed::ensure(CHAT, &addr).await?;
    let _lock = managed::CHAT_LOCK.lock().await;
    let old = overrides()?;
    let settings = options(&format!("{unit}\n{old}"));
    let mut changed = false;
    let result=async{
    let mut found=json!({"model":name,"cpu_threads":n,"threads":settings["threads"],"backend":settings["backend"],"results":[],"skipped":[]});
    if total>1{
       let mut active=settings["backend"].as_str().unwrap_or_default();
       let mut rows=Vec::new();
       let mut skipped=Vec::new();
       for (i,driver) in drivers.into_iter().enumerate(){
          idle(s)?;
          if active!=driver{
             job.progress("Starting the graphics backend",(i*counts.len()) as u64,total)?;
             changed=true;
             set(&addr,&config(&unit,&old,driver,counts[0])?).await?;
             active=driver;
          }
          for (j,&threads) in counts.iter().enumerate(){
             let label=if driver.is_empty(){"the default driver"}else{"Vulkan"};
             job.progress(&format!("Measuring {label} with {threads} CPU threads"),(i*counts.len()+j) as u64,total)?;
             let Some(row)=measure(s,&addr,model,driver,threads).await?else{skipped.push(driver);break};
             rows.push(row)
          }
       }
       let chosen=select(&rows).ok_or_else(invalid)?;
       let backend=chosen["backend"].as_str().unwrap_or_default();
       let threads=chosen["threads"].as_u64().ok_or_else(invalid)?;
       idle(s)?;
       job.progress("Applying the measured settings",total,total)?;
       changed=true;
       set(&addr,&config(&unit,&old,backend,threads)?).await?;
       generate(s,&addr,model,"hi",json!({"num_predict":1})).await?;
       found["backend"]=backend.into();found["threads"]=threads.into();found["results"]=rows.into();found["skipped"]=json!(skipped);
    }
    found["engine_version"]=query(&addr,"/api/version",None).await?["version"].clone();
    found["at"]=chrono::Local::now().to_rfc3339().into();
    let path=root.join("tuning.json");
    store::save(&path,&found)?;
    changed=false;
    found["draft"]=draft(s,job,&addr,model).await?;
    store::save(&path,&found)?;
    Ok(json!({"ok":true,"message":describe(&found)}))
 }.await;
    if changed && result.is_err() {
        set(&addr, &old).await.map_err(|_| {
            Fault::failed("Tuning stopped and the previous engine settings could not be restored.")
        })?;
    }
    result
}

pub(in crate::session) fn start(s: Arc<Session>) -> Result {
    owned()?;
    idle(&s)?;
    let work = s.jobs.start(
        "tune",
        &["engine", "storage", "starter", "delete-model"],
        json!({"message":"Measuring local chat performance","completed":0,"total":0}),
    )?;
    let status = s.jobs.status("tune");
    tokio::spawn(async move {
        let result = run(&s, &work).await;
        work.finish(result)
    });
    Ok(status)
}
pub(in crate::session) fn route(s: Arc<Session>, r: &Input) -> Result {
    if r.method == "POST" {
        start(s)
    } else {
        // The reference adds the last tuning and its sentence to the progress.
        let mut status = s.jobs.status("tune");
        let found = record(&s);
        status["summary"] = if found.is_object() {
            describe(&found).into()
        } else {
            "".into()
        };
        status["tuning"] = found;
        Ok(status)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn near_fastest_prefers_less_cpu() {
        assert_eq!(candidates(32), vec![16, 8, 4, 2, 1]);
        let rows:Vec<_>=[(8,10.,70),(4,9.95,35),(2,9.99,50),(1,4.,5)].into_iter().map(|(threads,rate,load)|json!({"threads":threads,"read_per_second":500,"write_per_second":rate,"cpu_percent":load})).collect();
        assert_eq!(select(&rows).unwrap()["threads"], 4);
        assert_eq!(
            current(&json!({"parameters":"temperature 0.7\ndraft_num_predict 3"})),
            Some(3)
        )
    }
    #[test]
    fn summaries_match_the_reference_wording() {
        let found = json!({"threads":4,"cpu_threads":16,"backend":"vulkan","results":[
            {"backend":"","threads":16,"cpu_percent":80.0},{"backend":"vulkan","threads":4,"cpu_percent":30.0}],
            "draft":{"length":3,"previous":2,"results":[{"length":2,"write_per_second":10.0},{"length":3,"write_per_second":12.5}]}});
        assert_eq!(
            describe(&found),
            "The engine runs on Vulkan with 4 of this computer's 16 CPU threads: about as fast as before tuning, with 62% less CPU. It drafts 3 tokens ahead (12.5 tokens a second), 25% faster than the model's own setting of 2."
        );
        let plain = json!({"threads":16,"cpu_threads":32,"backend":"","results":[{"backend":"","threads":16,"cpu_percent":null}],"draft":null});
        assert_eq!(
            describe(&plain),
            "The engine runs on the graphics driver it came with with 16 of this computer's 32 CPU threads, the best it measured."
        );
        assert_eq!(
            describe(&json!({"results":[]})),
            "This computer has too few CPU threads to tune."
        );
        assert_eq!(round_even(62.5), 62);
        assert_eq!(round_even(63.5), 64);
        assert_eq!(general(39.57), "39.57");
        assert_eq!(general(12.0), "12");
        assert_eq!(general(1234567.0), "1.23457e+06");
    }
    #[test]
    fn engine_edits_keep_tuning() {
        let old = config("", "", "vulkan", 4).unwrap();
        let settings =
            options(&super::super::drop_in(options(&old), &json!({"memory_saver":true})).unwrap());
        assert_eq!(settings["threads"], 4);
        assert_eq!(settings["backend"], "vulkan");
    }
}
