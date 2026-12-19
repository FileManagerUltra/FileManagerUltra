//! The Windows firewall notice (`discovery-behind-firewall`, `network-browsing` spec).
//!
//! Discovery reports when mDNS announcements seem blocked: a host answered direct
//! questions but the listener on 5353 never heard it. On Windows the engine then reads
//! the connected network's profile (no administrator rights needed) and the Network pane
//! shows a banner offering the fix for that profile: make a Public network Private, or
//! allow this program on Private networks. Both fixes run a fixed PowerShell script
//! through Windows' administrator prompt, from a worker thread; the UI never waits.
//!
//! Only two values ever reach an elevated script: the interface index (a number) or this
//! program's own path (a single-quoted literal). Network names are untrusted (anyone can
//! name a Wi-Fi network) and are only shown, sanitised.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fm_vfs::FmError;

use crate::session::Session;

/// How long after a change the notice stays away while the listener catches up.
pub const SETTLE: Duration = Duration::from_secs(45);
/// After a failed or empty profile read, how long before detection may ask again.
const RECHECK: Duration = Duration::from_secs(300);
const MAX_PROFILE_OUTPUT: usize = 64 * 1024;
const MAX_PROFILES: usize = 32;
const MAX_NETWORK_NAME: usize = 64;
/// The elevated change waits for the user in the administrator prompt.
const CHANGE_TIMEOUT: Duration = Duration::from_secs(600);
const READ_TIMEOUT: Duration = Duration::from_secs(20);
/// `ERROR_CANCELLED`: the administrator prompt was declined.
const EXIT_CANCELLED: i32 = 1223;
/// The make-private script found the network no longer marked Public.
const EXIT_NOT_PUBLIC: i32 = 3;

/// Windows' network category.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Public,
    Private,
    /// Managed by the organisation: the notice only explains.
    Domain,
}

/// A connected network as Windows reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetProfile {
    pub if_index: u32,
    /// Display only, sanitised.
    pub network: String,
    pub profile: Profile,
}

/// How an elevated change ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Cancelled,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FirewallState {
    /// Nothing to show; detection may run.
    #[default]
    Idle,
    /// Reading the network profile.
    Checking,
    Blocked(NetProfile),
    /// "Make this network private…" pressed: the confirmation is open.
    Confirming(NetProfile),
    /// Waiting for Windows (the administrator prompt and the script).
    Changing(NetProfile),
    Failed(NetProfile, String),
    /// Nothing shown until then; then detection may run again.
    Quiet(Instant),
    /// "Not now": nothing more this session.
    Dismissed,
}

/// The Windows side, injectable for tests.
pub trait FirewallRunner: Send + Sync + std::fmt::Debug {
    fn profiles(&self) -> Result<Vec<NetProfile>, String>;
    fn make_private(&self, if_index: u32) -> Outcome;
    fn allow_private(&self, program: &Path) -> Outcome;
}

#[derive(Debug)]
enum Msg {
    Profiles(Result<Vec<NetProfile>, String>),
    Changed(Outcome),
}

#[derive(Debug)]
pub struct Firewall {
    state: FirewallState,
    runner: Arc<dyn FirewallRunner>,
    /// The notice exists only on Windows (tests switch it on).
    active: bool,
    inbox: Arc<Mutex<Vec<Msg>>>,
}

impl Default for Firewall {
    fn default() -> Self {
        Self {
            state: FirewallState::Idle,
            runner: Arc::new(PowerShell),
            active: cfg!(windows),
            inbox: Arc::default(),
        }
    }
}

impl Firewall {
    pub fn state(&self) -> &FirewallState {
        &self.state
    }

    /// Whether the notice can exist on this platform.
    pub fn active(&self) -> bool {
        self.active
    }

    /// The network the banner is about, while one is shown.
    pub fn shown(&self) -> Option<&NetProfile> {
        match &self.state {
            FirewallState::Blocked(p)
            | FirewallState::Confirming(p)
            | FirewallState::Changing(p)
            | FirewallState::Failed(p, _) => Some(p),
            _ => None,
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self.state,
            FirewallState::Checking | FirewallState::Changing(_)
        )
    }

    /// Use `runner` and switch the notice on or off (tests; another platform's runner).
    #[doc(hidden)]
    pub fn use_runner(&mut self, runner: Arc<dyn FirewallRunner>, active: bool) {
        self.runner = runner;
        self.active = active;
    }

    fn post(&self, msg: Msg) {
        match self.inbox.lock() {
            Ok(mut g) => g.push(msg),
            Err(p) => p.into_inner().push(msg),
        }
    }

    fn spawn(&self, name: &str, work: impl FnOnce(&dyn FirewallRunner) -> Msg + Send + 'static) {
        let runner = Arc::clone(&self.runner);
        let inbox = Arc::clone(&self.inbox);
        let spawned = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let msg = work(runner.as_ref());
                match inbox.lock() {
                    Ok(mut g) => g.push(msg),
                    Err(p) => p.into_inner().push(msg),
                }
            });
        if spawned.is_err() {
            self.post(Msg::Changed(Outcome::Failed(
                "Could not start the firewall helper".into(),
            )));
        }
    }

    /// Read the connected networks' profiles on a worker thread and log them through
    /// `sink` (a network probe). Changes no state; does nothing off Windows.
    pub(crate) fn log_profiles(
        &self,
        sink: impl Fn(crate::console::Level, String) + Send + 'static,
    ) {
        // Unit tests (the command fuzzer dispatches every command) never start PowerShell:
        // a child outliving its test holds the test harness's output pipes.
        if !self.active || cfg!(test) {
            return;
        }
        let runner = Arc::clone(&self.runner);
        let spawned = std::thread::Builder::new()
            .name("fm-firewall-log".into())
            .spawn(move || sink_profiles(&sink, &runner.profiles()));
        if let Err(e) = spawned {
            log::debug!("firewall log thread: {e}");
        }
    }

    /// Begin the elevated change for the shown network. Errors leave the state as it was.
    fn start_change(&mut self, p: NetProfile) -> Result<(), FmError> {
        match p.profile {
            Profile::Public => {
                let index = p.if_index;
                self.spawn("fm-firewall", move |r| Msg::Changed(r.make_private(index)));
            }
            Profile::Private => {
                let program = std::env::current_exe().map_err(|e| {
                    FmError::backend("firewall", format!("Cannot find this program: {e}"))
                })?;
                self.spawn("fm-firewall", move |r| {
                    Msg::Changed(r.allow_private(&program))
                });
            }
            Profile::Domain => {
                return Err(FmError::Unsupported(
                    "your organisation manages this network's firewall",
                ));
            }
        }
        self.state = FirewallState::Changing(p);
        Ok(())
    }

    /// `network.firewall.make_private`: open the confirmation, or, from it, start.
    pub(crate) fn make_private(&mut self) -> Result<(), FmError> {
        self.require_active()?;
        match self.state.clone() {
            FirewallState::Blocked(p) | FirewallState::Failed(p, _)
                if p.profile == Profile::Public =>
            {
                self.state = FirewallState::Confirming(p);
                Ok(())
            }
            FirewallState::Confirming(p) => self.start_change(p),
            _ => Err(nothing_to_change()),
        }
    }

    /// `network.firewall.allow_private`.
    pub(crate) fn allow_private(&mut self) -> Result<(), FmError> {
        self.require_active()?;
        match self.state.clone() {
            FirewallState::Blocked(p) | FirewallState::Failed(p, _)
                if p.profile == Profile::Private =>
            {
                self.start_change(p)
            }
            _ => Err(nothing_to_change()),
        }
    }

    /// `network.firewall.cancel`: close the confirmation.
    pub(crate) fn cancel(&mut self) -> Result<(), FmError> {
        self.require_active()?;
        match self.state.clone() {
            FirewallState::Confirming(p) => {
                self.state = FirewallState::Blocked(p);
                Ok(())
            }
            _ => Err(nothing_to_change()),
        }
    }

    /// `network.firewall.dismiss`: "Not now".
    pub(crate) fn dismiss(&mut self) -> Result<(), FmError> {
        self.require_active()?;
        match self.state {
            FirewallState::Changing(_) => Err(FmError::Unsupported(
                "the firewall change is still waiting for Windows",
            )),
            FirewallState::Blocked(_)
            | FirewallState::Confirming(_)
            | FirewallState::Failed(..) => {
                self.state = FirewallState::Dismissed;
                Ok(())
            }
            _ => Err(nothing_to_change()),
        }
    }

    pub(crate) fn can_make_private(&self) -> bool {
        self.active
            && matches!(&self.state,
                FirewallState::Blocked(p) | FirewallState::Failed(p, _) | FirewallState::Confirming(p)
                    if p.profile == Profile::Public)
    }

    pub(crate) fn can_allow_private(&self) -> bool {
        self.active
            && matches!(&self.state,
                FirewallState::Blocked(p) | FirewallState::Failed(p, _)
                    if p.profile == Profile::Private)
    }

    pub(crate) fn can_dismiss(&self) -> bool {
        self.active
            && matches!(
                self.state,
                FirewallState::Blocked(_)
                    | FirewallState::Confirming(_)
                    | FirewallState::Failed(..)
            )
    }

    pub(crate) fn can_cancel(&self) -> bool {
        self.active && matches!(self.state, FirewallState::Confirming(_))
    }

    fn require_active(&self) -> Result<(), FmError> {
        if self.active {
            Ok(())
        } else {
            Err(FmError::Unsupported(
                "the firewall notice is only available on Windows",
            ))
        }
    }
}

fn profile_name(p: Profile) -> &'static str {
    match p {
        Profile::Public => "Public",
        Profile::Private => "Private",
        Profile::Domain => "Domain",
    }
}

/// One Console line for a profile read: every connected network and its category.
fn profiles_line(rows: &Result<Vec<NetProfile>, String>) -> (crate::console::Level, String) {
    use crate::console::Level;
    match rows {
        Ok(rows) if rows.is_empty() => (Level::Info, "Windows reports no connected network".into()),
        Ok(rows) => {
            let parts: Vec<String> = rows
                .iter()
                .map(|r| {
                    format!(
                        "“{}” {} (interface {})",
                        r.network,
                        profile_name(r.profile),
                        r.if_index
                    )
                })
                .collect();
            (
                Level::Info,
                format!("Windows network profiles: {}", parts.join(", ")),
            )
        }
        Err(why) => (
            Level::Warn,
            format!("Windows network profiles could not be read: {why}"),
        ),
    }
}

fn sink_profiles(
    sink: &impl Fn(crate::console::Level, String),
    rows: &Result<Vec<NetProfile>, String>,
) {
    let (level, line) = profiles_line(rows);
    sink(level, line);
}

fn nothing_to_change() -> FmError {
    FmError::Unsupported("there is no firewall problem to fix right now")
}

/// The network the notice is about: a Public one first (the usual home network marked
/// Public), then Private, then Domain.
fn pick(rows: &[NetProfile]) -> Option<NetProfile> {
    [Profile::Public, Profile::Private, Profile::Domain]
        .iter()
        .find_map(|want| rows.iter().find(|r| r.profile == *want))
        .cloned()
}

impl Session {
    /// Apply firewall helper results and run detection. Returns whether anything changed.
    pub(crate) fn pump_firewall(&mut self) -> bool {
        let msgs: Vec<Msg> = match self.firewall.inbox.lock() {
            Ok(mut g) => std::mem::take(&mut *g),
            Err(p) => std::mem::take(&mut *p.into_inner()),
        };
        let now = Instant::now();
        let mut changed = !msgs.is_empty();
        for msg in msgs {
            self.apply_firewall(msg, now);
        }
        if !self.firewall.active {
            return changed;
        }
        let ready = match self.firewall.state {
            FirewallState::Idle => true,
            FirewallState::Quiet(until) => now >= until,
            _ => false,
        };
        if ready {
            let blocked = self
                .backends
                .network()
                .is_some_and(|net| net.announcements_blocked());
            if blocked && self.shows_network() {
                self.firewall.state = FirewallState::Checking;
                self.firewall
                    .spawn("fm-firewall-check", |r| Msg::Profiles(r.profiles()));
                changed = true;
            } else if matches!(self.firewall.state, FirewallState::Quiet(_)) && !blocked {
                self.firewall.state = FirewallState::Idle;
            }
        }
        changed
    }

    fn apply_firewall(&mut self, msg: Msg, now: Instant) {
        if let Msg::Profiles(rows) = &msg
            && self.firewall.state == FirewallState::Checking
        {
            use crate::console::{Level, Source};
            self.console.push(
                Source::Network,
                Level::Info,
                "Announcements seem blocked: a host answered direct questions but the mDNS \
                 listener never heard it; reading the Windows network profile",
                None,
            );
            let (level, line) = profiles_line(rows);
            self.console.push(Source::Network, level, &line, None);
        }
        let fw = &mut self.firewall;
        match (msg, fw.state.clone()) {
            (Msg::Profiles(Ok(rows)), FirewallState::Checking) => {
                fw.state = match pick(&rows) {
                    Some(p) => FirewallState::Blocked(p),
                    None => FirewallState::Quiet(now + RECHECK),
                };
            }
            (Msg::Profiles(Err(why)), FirewallState::Checking) => {
                log::debug!("firewall profile read: {why}");
                fw.state = FirewallState::Quiet(now + RECHECK);
            }
            (Msg::Changed(Outcome::Done), FirewallState::Changing(p)) => {
                fw.state = FirewallState::Quiet(now + SETTLE);
                let text = match p.profile {
                    Profile::Public => format!("“{}” is now a private network", p.network),
                    _ => "The app is now allowed on private networks".to_string(),
                };
                self.info = Some((text, now));
                if let Some(net) = self.backends.network() {
                    net.requery();
                }
            }
            (Msg::Changed(Outcome::Cancelled), FirewallState::Changing(p)) => {
                fw.state = FirewallState::Failed(
                    p,
                    "Windows did not get administrator approval; nothing was changed.".into(),
                );
            }
            (Msg::Changed(Outcome::Failed(why)), FirewallState::Changing(p)) => {
                fw.state = FirewallState::Failed(p, why);
            }
            // A result for a state that moved on (dismissed meanwhile) is dropped.
            _ => {}
        }
    }
}

// ---- Windows side: fixed PowerShell scripts -------------------------------------------

/// Reads the connected networks; needs no administrator rights.
const PROFILES_SCRIPT: &str = "$ErrorActionPreference='Stop'; \
Get-NetConnectionProfile | Select-Object InterfaceIndex, Name, \
@{n='Category';e={[string]$_.NetworkCategory}} | ConvertTo-Json -Compress";

/// `{INDEX}` is replaced by digits only.
const MAKE_PRIVATE_SCRIPT: &str = "$ErrorActionPreference='Stop'
$i = {INDEX}
$p = Get-NetConnectionProfile -InterfaceIndex $i
if ([string]$p.NetworkCategory -ne 'Public') { exit 3 }
Set-NetConnectionProfile -InterfaceIndex $i -NetworkCategory Private
exit 0
";

/// `{PROGRAM}` is replaced by a single-quoted literal, `{RULE}` by a literal of the fixed
/// rule name built from the brand. Block rules beat allow rules, so the script edits this
/// program's block rules on Private instead of only adding an allow rule.
const ALLOW_PRIVATE_SCRIPT: &str = "$ErrorActionPreference='Stop'
$exe = {PROGRAM}
$mine = Get-NetFirewallApplicationFilter -Program $exe -PolicyStore PersistentStore | Get-NetFirewallRule
foreach ($r in @($mine | Where-Object { $_.Direction -eq 'Inbound' -and $_.Action -eq 'Block' })) {
  $profiles = [string]$r.Profile
  if ($profiles -eq 'Any') { $profiles = 'Domain, Private, Public' }
  $set = @($profiles -split ',\\s*')
  if ($set -notcontains 'Private') { continue }
  if ($set.Count -eq 1) { Set-NetFirewallRule -InputObject $r -Action Allow }
  else { Set-NetFirewallRule -InputObject $r -Profile (($set | Where-Object { $_ -ne 'Private' }) -join ',') }
}
$mine = Get-NetFirewallApplicationFilter -Program $exe -PolicyStore PersistentStore | Get-NetFirewallRule
$ok = @($mine | Where-Object { $_.Direction -eq 'Inbound' -and $_.Action -eq 'Allow' -and [string]$_.Enabled -eq 'True' -and ([string]$_.Profile -match 'Private|Any') })
if ($ok.Count -eq 0) { New-NetFirewallRule -DisplayName {RULE} -Direction Inbound -Action Allow -Program $exe -Profile Private | Out-Null }
exit 0
";

/// Runs the elevated script and passes its exit code on; a declined prompt exits 1223.
const ELEVATE_SCRIPT: &str = "$ErrorActionPreference='Stop'
try {
  $p = Start-Process -FilePath powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand','{B64}'
} catch {
  $e = $_.Exception
  while ($e) { if ($e -is [System.ComponentModel.Win32Exception] -and $e.NativeErrorCode -eq 1223) { exit 1223 }; $e = $e.InnerException }
  exit 2
}
exit $p.ExitCode
";

/// A PowerShell single-quoted literal of `text`. PowerShell also ends single-quoted
/// strings at the typographic quotes U+2018–U+201B, so those are doubled too. `None` for
/// text with control characters, which no path of ours contains.
pub fn ps_literal(text: &str) -> Option<String> {
    if text.chars().any(char::is_control) {
        return None;
    }
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    Some(out)
}

/// `text` as UTF-16LE, base64-encoded: what `powershell -EncodedCommand` takes.
pub fn encode_command(text: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                let at = (n >> (18 - 6 * i)) & 63;
                out.push(char::from(
                    ALPHABET.get(at as usize).copied().unwrap_or(b'A'),
                ));
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn make_private_script(if_index: u32) -> String {
    MAKE_PRIVATE_SCRIPT.replace("{INDEX}", &if_index.to_string())
}

/// `None` when the path cannot be a literal (control characters).
pub fn allow_private_script(program: &Path) -> Option<String> {
    let exe = ps_literal(program.to_str()?)?;
    let rule = ps_literal(&format!("{} (private networks)", fm_brand::APP_NAME))?;
    // The rule name first: the program literal must not be searched for placeholders.
    Some(
        ALLOW_PRIVATE_SCRIPT
            .replace("{RULE}", &rule)
            .replace("{PROGRAM}", &exe),
    )
}

/// The non-elevated command that asks Windows to run `inner` as administrator.
pub fn elevate_script(inner: &str) -> String {
    ELEVATE_SCRIPT.replace("{B64}", &encode_command(inner))
}

/// Windows' display text for a network, safe to show: no control or bidi-override
/// characters, capped.
pub fn network_display(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c,
                    '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .take(MAX_NETWORK_NAME)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "this network".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Parse [`PROFILES_SCRIPT`]'s output: one object or an array of them.
pub fn parse_profiles(bytes: &[u8]) -> Result<Vec<NetProfile>, String> {
    if bytes.len() > MAX_PROFILE_OUTPUT {
        return Err("network profile output too large".into());
    }
    let text = String::from_utf8_lossy(bytes);
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let value: serde_json::Value =
        serde_json::from_str(text.trim()).map_err(|e| format!("network profiles: {e}"))?;
    let rows = match value {
        serde_json::Value::Array(rows) => rows,
        other => vec![other],
    };
    Ok(rows
        .iter()
        .take(MAX_PROFILES)
        .filter_map(|row| {
            let if_index = u32::try_from(row.get("InterfaceIndex")?.as_u64()?).ok()?;
            let profile = match row.get("Category")?.as_str()? {
                "Public" => Profile::Public,
                "Private" => Profile::Private,
                "DomainAuthenticated" => Profile::Domain,
                _ => return None,
            };
            let network = network_display(row.get("Name").and_then(|n| n.as_str()).unwrap_or(""));
            Some(NetProfile {
                if_index,
                network,
                profile,
            })
        })
        .collect())
}

fn make_private_failed() -> String {
    "Windows could not make the network private. Open Settings › Network & internet, choose \
     the Wi-Fi or Ethernet network and set Network profile type to Private."
        .to_string()
}

fn allow_private_failed() -> String {
    format!(
        "Windows could not change the firewall. Open Windows Security › Firewall & network \
         protection › Allow an app through firewall, choose Change settings and tick Private \
         for {}.",
        fm_brand::APP_NAME
    )
}

/// The real runner: PowerShell in a hidden window.
#[derive(Debug)]
struct PowerShell;

impl FirewallRunner for PowerShell {
    fn profiles(&self) -> Result<Vec<NetProfile>, String> {
        if !cfg!(windows) {
            return Err("only available on Windows".into());
        }
        let (code, out) = run_powershell(PROFILES_SCRIPT, READ_TIMEOUT)?;
        if code != 0 {
            return Err(format!("Get-NetConnectionProfile exited with {code}"));
        }
        parse_profiles(&out)
    }

    fn make_private(&self, if_index: u32) -> Outcome {
        elevated(&make_private_script(if_index), make_private_failed)
    }

    fn allow_private(&self, program: &Path) -> Outcome {
        match allow_private_script(program) {
            Some(script) => elevated(&script, allow_private_failed),
            None => Outcome::Failed(allow_private_failed()),
        }
    }
}

fn elevated(inner: &str, failed: fn() -> String) -> Outcome {
    if !cfg!(windows) {
        return Outcome::Failed("only available on Windows".into());
    }
    match run_powershell(&elevate_script(inner), CHANGE_TIMEOUT) {
        Ok((0, _)) => Outcome::Done,
        Ok((EXIT_CANCELLED, _)) => Outcome::Cancelled,
        Ok((EXIT_NOT_PUBLIC, _)) => {
            Outcome::Failed("The network is no longer marked Public; nothing was changed.".into())
        }
        Ok((code, _)) => {
            log::debug!("firewall change exited with {code}");
            Outcome::Failed(failed())
        }
        Err(why) => {
            log::debug!("firewall change: {why}");
            Outcome::Failed(failed())
        }
    }
}

/// Run `script` in a hidden, non-interactive PowerShell; returns its exit code and up to
/// [`MAX_PROFILE_OUTPUT`] bytes of output. Killed after `timeout`.
fn run_powershell(script: &str, timeout: Duration) -> Result<(i32, Vec<u8>), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start PowerShell: {e}"))?;
    let stdout = child.stdout.take().ok_or("no output pipe")?;
    let reader = std::thread::Builder::new()
        .name("fm-firewall-out".into())
        .spawn(move || {
            let mut out = Vec::new();
            let _ = stdout
                .take(MAX_PROFILE_OUTPUT as u64 + 1)
                .read_to_end(&mut out);
            out
        })
        .map_err(|e| format!("cannot read PowerShell output: {e}"))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match other {
                    Err(e) => format!("waiting for PowerShell: {e}"),
                    _ => "PowerShell timed out".into(),
                });
            }
        }
    };
    let out = reader.join().unwrap_or_default();
    Ok((status.code().unwrap_or(-1), out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_parse_from_one_object_or_a_list() {
        let one = br#"{"InterfaceIndex":16,"Name":"SecuDrome 2","Category":"Public"}"#;
        assert_eq!(
            parse_profiles(one).unwrap(),
            vec![NetProfile {
                if_index: 16,
                network: "SecuDrome 2".into(),
                profile: Profile::Public
            }]
        );
        let many = br#"[{"InterfaceIndex":3,"Name":"Office","Category":"DomainAuthenticated"},
            {"InterfaceIndex":7,"Name":"Home","Category":"Private"}]"#;
        let rows = parse_profiles(many).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].profile, Profile::Domain);
        assert_eq!(rows[1].profile, Profile::Private);
        assert_eq!(parse_profiles(b"").unwrap(), vec![]);
        assert_eq!(parse_profiles(b"  \r\n").unwrap(), vec![]);
    }

    #[test]
    fn hostile_profile_output_is_skipped_or_refused() {
        assert!(parse_profiles(b"not json").is_err());
        assert!(parse_profiles(&vec![b' '; MAX_PROFILE_OUTPUT + 1]).is_err());
        let rows = parse_profiles(
            br#"[{"InterfaceIndex":-1,"Name":"a","Category":"Public"},
                 {"InterfaceIndex":99999999999,"Name":"b","Category":"Public"},
                 {"InterfaceIndex":"5","Name":"c","Category":"Public"},
                 {"InterfaceIndex":5,"Name":"d","Category":"Weird"},
                 {"InterfaceIndex":5,"Category":"Private"},
                 7, null, "x"]"#,
        )
        .unwrap();
        assert_eq!(
            rows,
            vec![NetProfile {
                if_index: 5,
                network: "this network".into(),
                profile: Profile::Private
            }]
        );
        let many: String = format!(
            "[{}]",
            vec![r#"{"InterfaceIndex":1,"Name":"n","Category":"Public"}"#; 100].join(",")
        );
        assert_eq!(parse_profiles(many.as_bytes()).unwrap().len(), MAX_PROFILES);
    }

    #[test]
    fn network_names_are_cleaned_for_display() {
        assert_eq!(
            network_display("Home\u{202E}txt.exe\u{0007}"),
            "Hometxt.exe"
        );
        assert_eq!(
            network_display("x'; Remove-Item -Recurse C:\\ #"),
            "x'; Remove-Item -Recurse C:\\ #"
        );
        assert_eq!(
            network_display(&"w".repeat(500)).chars().count(),
            MAX_NETWORK_NAME
        );
        assert_eq!(network_display(" \u{2066}\u{2069} "), "this network");
    }

    #[test]
    fn literals_double_every_kind_of_single_quote() {
        assert_eq!(
            ps_literal("C:\\Apps\\fm.exe").unwrap(),
            "'C:\\Apps\\fm.exe'"
        );
        assert_eq!(
            ps_literal("C:\\it's\\fm.exe").unwrap(),
            "'C:\\it''s\\fm.exe'"
        );
        assert_eq!(
            ps_literal("a\u{2018}b\u{2019}c\u{201A}d\u{201B}e").unwrap(),
            "'a\u{2018}\u{2018}b\u{2019}\u{2019}c\u{201A}\u{201A}d\u{201B}\u{201B}e'"
        );
        // Inside single quotes nothing else is special: $(), ; and backticks stay text.
        assert_eq!(ps_literal("$(id);`n").unwrap(), "'$(id);`n'");
        assert_eq!(ps_literal("a\nb"), None);
        assert_eq!(ps_literal("a\u{0}b"), None);
    }

    #[test]
    fn hostile_paths_become_one_literal_in_the_script() {
        for path in [
            "C:\\x'; Remove-Item -Recurse C:\\ #\\fm.exe",
            "C:\\$(Get-Process)\\fm.exe",
            "C:\\`whoami`\\fm.exe",
            "C:\\a\u{2019}; calc; \u{2018}\\fm.exe",
            "C:\\{RULE}\\{PROGRAM}\\fm.exe",
            "C:\\Programme\\Übersicht\\fm.exe",
        ] {
            let script = allow_private_script(Path::new(path)).unwrap();
            let literal = ps_literal(path).unwrap();
            let rule = ps_literal(&format!("{} (private networks)", fm_brand::APP_NAME)).unwrap();
            let expected = ALLOW_PRIVATE_SCRIPT
                .replace("{RULE}", &rule)
                .replace("{PROGRAM}", &literal);
            assert_eq!(script, expected, "{path}");
            assert_eq!(script.matches(&literal).count(), 1, "{path}");
        }
        assert!(allow_private_script(Path::new("C:\\a\nb\\fm.exe")).is_none());
    }

    #[test]
    fn make_private_inserts_only_digits() {
        let script = make_private_script(16);
        assert_eq!(script, MAKE_PRIVATE_SCRIPT.replace("{INDEX}", "16"));
        assert!(script.contains("$i = 16\n"));
        assert!(make_private_script(u32::MAX).contains("$i = 4294967295\n"));
    }

    #[test]
    fn commands_are_encoded_as_utf16_base64() {
        assert_eq!(encode_command(""), "");
        assert_eq!(encode_command("a"), "YQA=");
        assert_eq!(encode_command("ab"), "YQBiAA==");
        assert_eq!(encode_command("abc"), "YQBiAGMA");
        // Decode back to prove the round trip for a whole script.
        let script = make_private_script(7);
        let encoded = encode_command(&script);
        assert_eq!(decode_utf16_base64(&encoded), script);
        let elevate = elevate_script(&script);
        assert!(elevate.contains(&format!("'-EncodedCommand','{encoded}'")));
        assert!(
            !elevate.contains("Set-NetConnectionProfile"),
            "the inner script travels encoded"
        );
    }

    fn decode_utf16_base64(s: &str) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut bits = 0u32;
        let mut n = 0;
        let mut bytes = Vec::new();
        for c in s.bytes().filter(|c| *c != b'=') {
            bits = bits << 6 | ALPHABET.iter().position(|a| *a == c).unwrap() as u32;
            n += 6;
            if n >= 8 {
                n -= 8;
                bytes.push((bits >> n) as u8);
            }
        }
        let units: Vec<u16> = bytes
            .chunks(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn a_public_network_is_picked_before_private_and_domain() {
        let row = |i, profile| NetProfile {
            if_index: i,
            network: "n".into(),
            profile,
        };
        let rows = [
            row(1, Profile::Domain),
            row(2, Profile::Private),
            row(3, Profile::Public),
        ];
        assert_eq!(pick(&rows).map(|p| p.if_index), Some(3));
        assert_eq!(pick(&rows[..2]).map(|p| p.if_index), Some(2));
        assert_eq!(pick(&[]), None);
    }
}
