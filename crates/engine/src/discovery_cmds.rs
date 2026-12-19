//! `network.probe`: ask every discovery path at once and report, in the Console, what
//! each one hears (`network-browsing` spec, "Discovery log and probe").

use fm_vfs::FmError;

use crate::console::{Level, Source};
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// The mDNS library's `log` target, captured during a probe.
const MDNS_CRATE: &str = "mdns_sd";
/// A probe reports within 12 s; the capture covers that and a little more.
const CAPTURE_FOR: std::time::Duration = std::time::Duration::from_secs(15);
const CAPTURE_LINES: usize = 300;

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
            // What the mDNS library itself does meanwhile: which packets reach its
            // socket, on which interface, and why it drops any.
            // (The capture is process-wide: unit tests leave it to its own test.)
            if !cfg!(test) {
                let library = s.console.trace_sink(Source::Network);
                crate::diag::capture(MDNS_CRATE, CAPTURE_FOR, CAPTURE_LINES, move |line| {
                    library(format!("mDNS library: {line}"));
                });
            }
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
