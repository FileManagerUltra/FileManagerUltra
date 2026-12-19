//! The Windows firewall notice's commands (`network-browsing` spec, "Firewall notice").
//! They take no parameters: the only values the fixes use come from the Session's own
//! state (the interface index Windows reported) and the operating system (this
//! program's path), never from a caller.

use fm_vfs::FmError;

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

/// `network.firewall.make_private` — first press opens the confirmation, the press in
/// the confirmation asks Windows (administrator prompt) to make the network Private.
pub fn make_private() -> CommandSpec {
    CommandSpec {
        id: "network.firewall.make_private",
        label: "Make This Network Private…",
        menu: &["File", "Network", "Make This Network Private…"],
        shortcut: None,
        params: "none",
        enabled: |s| s.firewall.can_make_private(),
        run: |s: &mut Session, p: &Params| {
            no_params(p)?;
            s.firewall.make_private()
        },
    }
}

/// `network.firewall.allow_private` — allow this program on Private networks
/// (administrator prompt).
pub fn allow_private() -> CommandSpec {
    CommandSpec {
        id: "network.firewall.allow_private",
        label: "Allow on Private Networks",
        menu: &["File", "Network", "Allow on Private Networks"],
        shortcut: None,
        params: "none",
        enabled: |s| s.firewall.can_allow_private(),
        run: |s: &mut Session, p: &Params| {
            no_params(p)?;
            s.firewall.allow_private()
        },
    }
}

/// `network.firewall.cancel` — close the make-private confirmation.
pub fn cancel() -> CommandSpec {
    CommandSpec {
        id: "network.firewall.cancel",
        label: "Keep Network Type",
        menu: &["File", "Network", "Keep Network Type"],
        shortcut: None,
        params: "none",
        enabled: |s| s.firewall.can_cancel(),
        run: |s: &mut Session, p: &Params| {
            no_params(p)?;
            s.firewall.cancel()
        },
    }
}

/// `network.firewall.dismiss` — "Not now": hide the notice for this session.
pub fn dismiss() -> CommandSpec {
    CommandSpec {
        id: "network.firewall.dismiss",
        label: "Hide Firewall Notice",
        menu: &["File", "Network", "Hide Firewall Notice"],
        shortcut: None,
        params: "none",
        enabled: |s| s.firewall.can_dismiss(),
        run: |s: &mut Session, p: &Params| {
            no_params(p)?;
            s.firewall.dismiss()
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![make_private(), allow_private(), cancel(), dismiss()]
}
