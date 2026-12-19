//! `network.probe`: ask every discovery path at once and report, in the Console, what
//! each one hears (`network-browsing` spec, "Discovery log and probe").

use fm_vfs::FmError;

use crate::console::{Level, Source};
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

fn no_params(p: &Params) -> Result<(), FmError> {
    match p {
        Params::Null => Ok(()),
        Params::Object(map) if map.is_empty() => Ok(()),
        _ => Err(FmError::InvalidParams(
            "this command takes no parameters".to_string(),
        )),
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "network.probe",
        label: "Probe Network",
        menu: &["View", "Probe Network"],
        shortcut: None,
        params: "none",
        enabled: |s| s.backends.network().is_some(),
        run: |s: &mut Session, p: &Params| {
            no_params(p)?;
            let net = s
                .backends
                .network()
                .cloned()
                .ok_or(FmError::Unsupported("there is no Network folder to probe"))?;
            s.console.open = true;
            if !net.probe() {
                s.console.push(
                    Source::Network,
                    Level::Info,
                    "A network probe is already running",
                    None,
                );
                return Ok(());
            }
            s.console.push(
                Source::Network,
                Level::Info,
                "Network probe started: asking every interface; the report follows in a few seconds",
                None,
            );
            s.firewall.log_profiles(s.console.sink(Source::Network));
            Ok(())
        },
    }]
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn session_with_fixed_network() -> Session {
        let mut s = Session::new().expect("session");
        let hosts = fm_discovery::HostList::new();
        s.backends
            .register_network(Arc::new(fm_discovery::NetworkFs::fixed(hosts)));
        s.trace_network();
        s
    }

    #[test]
    fn a_probe_opens_the_console_and_says_it_started() {
        let mut s = session_with_fixed_network();
        assert!(!s.console.open);
        s.dispatch("network.probe", &Params::Null).expect("probe");
        assert!(s.console.open);
        assert!(
            s.console
                .entries()
                .any(|e| e.source == Source::Network && e.text.starts_with("Network probe started"))
        );
    }

    #[test]
    fn bad_params_are_refused() {
        let mut s = session_with_fixed_network();
        for bad in [
            serde_json::json!({"x": 1}),
            serde_json::json!(3),
            serde_json::json!("go"),
        ] {
            assert!(s.dispatch("network.probe", &bad).is_err(), "{bad}");
        }
    }
}
