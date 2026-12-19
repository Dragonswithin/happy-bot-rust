//! Generic D-Bus calls for desktop features no other tool covers, ported
//! from Happy Bot KDE `tools/system.py` (`dbus_call`).
//!
//! The call runs `qdbus6`, which introspects the method and converts the
//! caller's text arguments, on the session bus or with `--system`. Booleans
//! are passed as `true` or `false`, other values as their text. The risk is
//! decided before this runs: `system_tools::danger` keeps only the
//! reference's two known calls at `change` and asks for one-time danger
//! approval for every other method. The reply text is returned unchanged.
use super::{Fault, Result, Value, checked, kde::scalar, text};

pub(super) async fn dbus_call(args: &Value) -> Result<String> {
    let bus = args["bus"].as_str().unwrap_or("session");
    if !matches!(bus, "session" | "system") {
        return Err(Fault::invalid("'bus' must be 'session' or 'system'."));
    }
    let (service, path, method) = (
        text(args, "service")?,
        text(args, "path")?,
        text(args, "method")?,
    );
    let values = match &args["arguments"] {
        Value::Null => vec![],
        Value::Array(a) => a
            .iter()
            .map(|v| scalar(v).unwrap_or_else(|| v.to_string()))
            .collect(),
        _ => return Err(Fault::invalid("'arguments' must be a list.")),
    };
    let mut command = vec![];
    if bus == "system" {
        command.push("--system")
    }
    command.extend([service, path, method]);
    command.extend(values.iter().map(String::as_str));
    let said = checked("qdbus6", &command, 20).await?;
    Ok(if said.is_empty() {
        "(the call returned nothing)".into()
    } else {
        said
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn arguments_are_checked_first() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        for args in [
            serde_json::json!({"bus":"other","service":"a","path":"/","method":"m"}),
            serde_json::json!({"service":"a","path":"/","method":"m","arguments":"x"}),
            serde_json::json!({"service":"","path":"/","method":"m"}),
        ] {
            assert!(rt.block_on(super::dbus_call(&args)).unwrap_err().code == "invalid");
        }
    }
}
