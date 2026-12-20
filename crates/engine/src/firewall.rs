//! The Windows firewall notice (`discovery-behind-firewall`, `network-browsing` spec).
//!
//! Discovery reports when mDNS announcements seem blocked: a host answered direct
//! questions but the listener on 5353 never heard it. On Windows the engine then reads,
//! without administrator rights, the connected network's profile, the firewall's state
//! for it and this program's inbound rules (`firewall-suggestion`). Only when the firewall
//! can be the cause does the Activity panel suggest the fix for that profile: make a
//! Public network Private, or allow this program on Private networks. When the rules
//! already let the app in, the Console says announcements are missing for another reason
//! (adapter, driver, router). Both fixes run a fixed PowerShell script through Windows'
//! administrator prompt, from a worker thread; the UI never waits.
//!
//! Only two values ever reach an elevated script: the interface index (a number) or this
//! program's own path (a single-quoted literal). The rule read gets the path through its
//! environment. Network names are untrusted (anyone can name a Wi-Fi network) and are
//! only shown, sanitised.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fm_vfs::FmError;

use crate::session::Session;

/// How long after a change the notice stays away while the listener catches up.
pub const SETTLE: Duration = Duration::from_secs(45);
/// After a failed or empty profile read, how long before detection may ask again.
const RECHECK: Duration = Duration::from_secs(300);
/// After a check found the firewall not to blame, how long before checking again.
const NOT_FIREWALL_RECHECK: Duration = Duration::from_secs(900);
/// At most this many rules are read from the check's output.
const MAX_RULES: usize = 64;
/// The environment variable the rule read takes this program's path from.
const PROGRAM_ENV: &str = "FMU_PROGRAM";
const MDNS_PORT: u16 = 5353;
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

/// The firewall's settings for one profile (`INetFwPolicy2`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileFirewall {
    pub profile: Profile,
    pub enabled: bool,
    pub block_all: bool,
    /// Inbound traffic no rule matches is allowed.
    pub default_allow: bool,
}

/// An inbound rule of this program, or a block rule for every program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub enabled: bool,
    pub allow: bool,
    /// For this program (`false`: a rule for every program).
    pub own: bool,
    /// IANA protocol number; 256 is any.
    pub protocol: u16,
    /// `LocalPorts` as Windows shows it ("*", "5353", "5000-6000,7000").
    pub ports: String,
    /// `NET_FW_PROFILE2` bits: Domain 1, Private 2, Public 4.
    pub profiles: u32,
}

/// What the firewall says about this program; `None` parts could not be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub profiles: Vec<ProfileFirewall>,
    pub rules: Vec<Rule>,
}

/// One check: the connected networks, and the firewall's view when it could be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Check {
    pub networks: Vec<NetProfile>,
    pub rules: Option<Rules>,
}

/// Whether the firewall can be why announcements are missing on a network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// The firewall is off for the profile, or lets unmatched traffic in.
    Off,
    /// This program's rules let mDNS in.
    Allowed,
    /// No rule lets it in, or one blocks it.
    Blocked,
    /// The rules could not be read.
    Unknown,
}

impl Coverage {
    /// Whether the firewall can be the cause, so a fix is worth suggesting.
    pub fn suggests_fix(self) -> bool {
        matches!(self, Self::Blocked | Self::Unknown)
    }
}

fn profile_bit(p: Profile) -> u32 {
    match p {
        Profile::Domain => 1,
        Profile::Private => 2,
        Profile::Public => 4,
    }
}

/// Whether a `LocalPorts` value includes the mDNS port. Unknown keywords ("RPC", "Teredo")
/// do not.
fn ports_include(ports: &str, port: u16) -> bool {
    ports.split(',').take(256).map(str::trim).any(|part| {
        if part == "*" || part.eq_ignore_ascii_case("any") {
            return true;
        }
        match part.split_once('-') {
            Some((lo, hi)) => matches!(
                (lo.trim().parse::<u16>(), hi.trim().parse::<u16>()),
                (Ok(lo), Ok(hi)) if lo <= port && port <= hi
            ),
            None => part.parse::<u16>() == Ok(port),
        }
    })
}

impl Rule {
    /// Whether the rule applies to inbound mDNS on `profile`.
    fn applies(&self, profile: Profile) -> bool {
        self.enabled
            && self.profiles & profile_bit(profile) != 0
            && matches!(self.protocol, 17 | 256)
            && ports_include(&self.ports, MDNS_PORT)
    }
}

/// The verdict for `profile`. A block rule beats an allow rule, as in Windows.
pub fn coverage(rules: Option<&Rules>, profile: Profile) -> Coverage {
    let Some(rules) = rules else {
        return Coverage::Unknown;
    };
    let Some(fw) = rules.profiles.iter().find(|f| f.profile == profile) else {
        return Coverage::Unknown;
    };
    if !fw.enabled {
        return Coverage::Off;
    }
    if fw.block_all {
        return Coverage::Blocked;
    }
    let applying = || rules.rules.iter().filter(|r| r.applies(profile));
    if applying().any(|r| !r.allow) {
        return Coverage::Blocked;
    }
    if fw.default_allow || applying().any(|r| r.allow && r.own) {
        Coverage::Allowed
    } else {
        Coverage::Blocked
    }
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
    /// The networks plus the firewall's state and this program's rules. By default only
    /// the networks (rules unknown).
    fn check(&self) -> Result<Check, String> {
        Ok(Check {
            networks: self.profiles()?,
            rules: None,
        })
    }
    fn make_private(&self, if_index: u32) -> Outcome;
    fn allow_private(&self, program: &Path) -> Outcome;
}

#[derive(Debug)]
enum Msg {
    Checked(Result<Check, String>),
    Changed(Outcome),
}

#[derive(Debug)]
pub struct Firewall {
    state: FirewallState,
    runner: Arc<dyn FirewallRunner>,
    /// The notice exists only on Windows (tests switch it on).
    active: bool,
    inbox: Arc<Mutex<Vec<Msg>>>,
    /// The last check's verdict for the shown network.
    coverage: Option<Coverage>,
    /// The last "not the firewall" Console line, so a recheck repeats nothing.
    last_line: Option<String>,
}

impl Default for Firewall {
    fn default() -> Self {
        Self {
            state: FirewallState::Idle,
            runner: Arc::new(PowerShell),
            active: cfg!(windows),
            inbox: Arc::default(),
            coverage: None,
            last_line: None,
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

    /// The verdict of the last check (`Unknown`: the suggestion says "may be blocking").
    pub fn coverage(&self) -> Option<Coverage> {
        self.coverage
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
            .spawn(move || sink_check(&sink, &runner.check()));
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

fn sink_check(sink: &impl Fn(crate::console::Level, String), check: &Result<Check, String>) {
    let rows = check
        .as_ref()
        .map(|c| c.networks.clone())
        .map_err(Clone::clone);
    let (level, line) = profiles_line(&rows);
    sink(level, line);
    if let Ok(check) = check {
        sink(crate::console::Level::Info, rules_line(check));
        if let Some(line) = not_the_firewall_line(check) {
            sink(crate::console::Level::Info, line);
        }
    }
}

/// When the firewall lets mDNS in on every connected network, the line that says missing
/// announcements have another cause (a probe's report otherwise reads like a firewall
/// problem).
fn not_the_firewall_line(check: &Check) -> Option<String> {
    let rules = check.rules.as_ref()?;
    let all_let_in = !check.networks.is_empty()
        && check
            .networks
            .iter()
            .all(|n| !coverage(Some(rules), n.profile).suggests_fix());
    all_let_in.then(|| {
        "Windows Firewall lets announcements in, so if they are missing, the network \
         adapter, its driver or the router is dropping them"
            .to_string()
    })
}

fn coverage_text(c: Coverage) -> &'static str {
    match c {
        Coverage::Off => "the firewall is off or lets unmatched traffic in",
        Coverage::Allowed => "this program's rules let mDNS in",
        Coverage::Blocked => "no rule of this program lets mDNS in, or one blocks it",
        Coverage::Unknown => "the firewall rules could not be read",
    }
}

/// One Console line: the firewall's verdict per connected network, and the rule count.
fn rules_line(check: &Check) -> String {
    let Some(rules) = &check.rules else {
        return "Windows Firewall rules could not be read".into();
    };
    let own = rules.rules.iter().filter(|r| r.own).count();
    let verdicts: Vec<String> = check
        .networks
        .iter()
        .map(|n| {
            format!(
                "“{}” ({}): {}",
                n.network,
                profile_name(n.profile),
                coverage_text(coverage(Some(rules), n.profile))
            )
        })
        .collect();
    format!(
        "Windows Firewall: {own} inbound rule(s) for this program; {}",
        if verdicts.is_empty() {
            "no connected network".to_string()
        } else {
            verdicts.join("; ")
        }
    )
}

impl Session {
    fn log_check(&mut self, check: &Result<Check, String>) {
        use crate::console::{Level, Source};
        self.console.push(
            Source::Network,
            Level::Info,
            "Announcements seem blocked: a host answered direct questions but the mDNS \
             listener never heard it; reading the Windows network profile and firewall rules",
            None,
        );
        let rows = check
            .as_ref()
            .map(|c| c.networks.clone())
            .map_err(Clone::clone);
        let (level, line) = profiles_line(&rows);
        self.console.push(Source::Network, level, &line, None);
        if let Ok(check) = check {
            self.console
                .push(Source::Network, Level::Info, &rules_line(check), None);
        }
    }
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

/// The network a suggestion would be about, with its verdict: the first network whose
/// firewall can be the cause (Public first), else the first network the firewall lets in.
fn pick_for(check: &Check) -> Option<(NetProfile, Coverage)> {
    let rated: Vec<(NetProfile, Coverage)> = check
        .networks
        .iter()
        .map(|n| (n.clone(), coverage(check.rules.as_ref(), n.profile)))
        .collect();
    let suggest: Vec<NetProfile> = rated
        .iter()
        .filter(|(_, c)| c.suggests_fix())
        .map(|(n, _)| n.clone())
        .collect();
    match pick(&suggest) {
        Some(p) => {
            let c = rated
                .iter()
                .find(|(n, _)| *n == p)
                .map_or(Coverage::Unknown, |(_, c)| *c);
            Some((p, c))
        }
        None => rated.into_iter().next(),
    }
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
                    .spawn("fm-firewall-check", |r| Msg::Checked(r.check()));
                changed = true;
            } else if matches!(self.firewall.state, FirewallState::Quiet(_)) && !blocked {
                self.firewall.state = FirewallState::Idle;
            }
        }
        changed
    }

    fn apply_firewall(&mut self, msg: Msg, now: Instant) {
        if let Msg::Checked(check) = &msg
            && self.firewall.state == FirewallState::Checking
        {
            self.log_check(check);
        }
        let fw = &mut self.firewall;
        match (msg, fw.state.clone()) {
            (Msg::Checked(Ok(check)), FirewallState::Checking) => {
                let picked = pick_for(&check);
                fw.coverage = picked.as_ref().map(|(_, c)| *c);
                fw.state = match picked {
                    Some((p, c)) if c.suggests_fix() => {
                        fw.last_line = None;
                        FirewallState::Blocked(p)
                    }
                    Some((p, _)) => {
                        let line = format!(
                            "Announcements are missing for another reason: Windows Firewall \
                             lets them in on “{}”. The network adapter, its driver or the \
                             router may be dropping multicast; the app still finds devices \
                             by asking them directly",
                            p.network
                        );
                        if fw.last_line.as_deref() != Some(line.as_str()) {
                            fw.last_line = Some(line.clone());
                            self.console.push(
                                crate::console::Source::Network,
                                crate::console::Level::Info,
                                &line,
                                None,
                            );
                        }
                        FirewallState::Quiet(now + NOT_FIREWALL_RECHECK)
                    }
                    None => FirewallState::Quiet(now + RECHECK),
                };
            }
            (Msg::Checked(Err(why)), FirewallState::Checking) => {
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

/// Reads the connected networks, the firewall's state per profile and the inbound rules of
/// the program named in `$env:FMU_PROGRAM` (plus block rules for every program); needs no
/// administrator rights (`HNetCfg.FwPolicy2`, unlike the NetSecurity cmdlets). Nothing is
/// inserted into this text. A rule read failure leaves `rules` out.
const CHECK_SCRIPT: &str = "$ErrorActionPreference='Stop'
$out = [ordered]@{}
$out.profiles = @(Get-NetConnectionProfile | Select-Object InterfaceIndex, Name, @{n='Category';e={[string]$_.NetworkCategory}})
try {
  $fw = New-Object -ComObject HNetCfg.FwPolicy2
  $exe = $env:FMU_PROGRAM
  $out.firewall = @(1,2,4 | ForEach-Object { [ordered]@{ type=$_; enabled=[bool]$fw.FirewallEnabled($_); blockAll=[bool]$fw.BlockAllInboundTraffic($_); defaultIn=[int]$fw.DefaultInboundAction($_) } })
  $out.rules = @($fw.Rules | Where-Object { $_.Direction -eq 1 -and (($_.ApplicationName -and $exe -and ([Environment]::ExpandEnvironmentVariables($_.ApplicationName) -ieq $exe)) -or (-not $_.ApplicationName -and -not $_.ServiceName -and $_.Action -eq 0)) } | Select-Object -First 64 | ForEach-Object { [ordered]@{ enabled=[bool]$_.Enabled; action=[int]$_.Action; own=[bool]$_.ApplicationName; protocol=[int]$_.Protocol; ports=[string]$_.LocalPorts; profiles=[int]$_.Profiles } })
} catch { $out.rulesError = 'unreadable' }
$out | ConvertTo-Json -Compress -Depth 4
";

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

fn as_list(v: Option<&serde_json::Value>) -> Vec<&serde_json::Value> {
    match v {
        Some(serde_json::Value::Array(rows)) => rows.iter().collect(),
        Some(serde_json::Value::Null) | None => Vec::new(),
        Some(other) => vec![other],
    }
}

fn parse_rule(row: &serde_json::Value) -> Option<Rule> {
    let ports = row.get("ports").and_then(|p| p.as_str()).unwrap_or("*");
    Some(Rule {
        enabled: row.get("enabled")?.as_bool()?,
        allow: match row.get("action")?.as_u64()? {
            0 => false,
            1 => true,
            _ => return None,
        },
        own: row.get("own")?.as_bool()?,
        protocol: u16::try_from(row.get("protocol")?.as_u64()?).ok()?,
        // A port list longer than any real one is not trusted to include 5353.
        ports: if ports.len() > 1024 {
            String::new()
        } else {
            ports.to_string()
        },
        profiles: u32::try_from(row.get("profiles")?.as_i64()? & 0x7FFF_FFFF).ok()?,
    })
}

fn parse_profile_firewall(row: &serde_json::Value) -> Option<ProfileFirewall> {
    let profile = match row.get("type")?.as_u64()? {
        1 => Profile::Domain,
        2 => Profile::Private,
        4 => Profile::Public,
        _ => return None,
    };
    Some(ProfileFirewall {
        profile,
        enabled: row.get("enabled")?.as_bool()?,
        block_all: row.get("blockAll")?.as_bool()?,
        default_allow: row.get("defaultIn")?.as_u64()? == 1,
    })
}

/// Parse [`CHECK_SCRIPT`]'s output. The networks part is required; the firewall part is
/// `None` when it is missing, reported unreadable, or any profile's state is malformed.
pub fn parse_check(bytes: &[u8]) -> Result<Check, String> {
    if bytes.len() > MAX_PROFILE_OUTPUT {
        return Err("firewall check output too large".into());
    }
    let text = String::from_utf8_lossy(bytes);
    let value: serde_json::Value =
        serde_json::from_str(text.trim()).map_err(|e| format!("firewall check: {e}"))?;
    let networks_json = serde_json::to_vec(
        &as_list(value.get("profiles"))
            .into_iter()
            .cloned()
            .collect::<Vec<_>>(),
    )
    .map_err(|e| format!("firewall check: {e}"))?;
    let networks = parse_profiles(&networks_json)?;
    let rules = if value.get("rulesError").is_some() {
        None
    } else {
        let profiles: Option<Vec<ProfileFirewall>> = as_list(value.get("firewall"))
            .into_iter()
            .take(3)
            .map(parse_profile_firewall)
            .collect();
        profiles.filter(|p| !p.is_empty()).map(|profiles| Rules {
            profiles,
            rules: as_list(value.get("rules"))
                .into_iter()
                .take(MAX_RULES)
                .filter_map(parse_rule)
                .collect(),
        })
    };
    Ok(Check { networks, rules })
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
        let (code, out) = run_powershell(PROFILES_SCRIPT, READ_TIMEOUT, None)?;
        if code != 0 {
            return Err(format!("Get-NetConnectionProfile exited with {code}"));
        }
        parse_profiles(&out)
    }

    fn check(&self) -> Result<Check, String> {
        if !cfg!(windows) {
            return Err("only available on Windows".into());
        }
        let program = std::env::current_exe().map_err(|e| format!("this program's path: {e}"))?;
        let (code, out) = run_powershell(
            CHECK_SCRIPT,
            READ_TIMEOUT,
            Some((PROGRAM_ENV, program.as_os_str())),
        )?;
        if code != 0 {
            return Err(format!("the firewall check exited with {code}"));
        }
        parse_check(&out)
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
    match run_powershell(&elevate_script(inner), CHANGE_TIMEOUT, None) {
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
fn run_powershell(
    script: &str,
    timeout: Duration,
    env: Option<(&str, &std::ffi::OsStr)>,
) -> Result<(i32, Vec<u8>), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some((key, value)) = env {
        cmd.env(key, value);
    }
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
    fn fw(profile: Profile, enabled: bool) -> ProfileFirewall {
        ProfileFirewall {
            profile,
            enabled,
            block_all: false,
            default_allow: false,
        }
    }

    fn rule(allow: bool, protocol: u16, ports: &str, profiles: u32) -> Rule {
        Rule {
            enabled: true,
            allow,
            own: true,
            protocol,
            ports: ports.into(),
            profiles,
        }
    }

    fn all_on(rules: Vec<Rule>) -> Rules {
        Rules {
            profiles: vec![
                fw(Profile::Domain, true),
                fw(Profile::Private, true),
                fw(Profile::Public, true),
            ],
            rules,
        }
    }

    #[test]
    fn mdns_ports_are_found_in_windows_port_lists() {
        for yes in [
            "*",
            "Any",
            "5353",
            "80,5353",
            "5000-6000",
            " 5353 ",
            "1-65535",
        ] {
            assert!(ports_include(yes, 5353), "{yes}");
        }
        for no in [
            "",
            "80",
            "5354",
            "6000-5000",
            "RPC",
            "Teredo",
            "x-y",
            "5353-",
        ] {
            assert!(!ports_include(no, 5353), "{no}");
        }
    }

    #[test]
    fn the_verdict_follows_windows_rule_order() {
        use Coverage::*;
        let private = Profile::Private;
        // The user's PC: UDP and TCP allow rules on Private|Public.
        let pc = all_on(vec![rule(true, 17, "*", 6), rule(true, 6, "*", 6)]);
        assert_eq!(coverage(Some(&pc), private), Allowed);
        assert_eq!(coverage(Some(&pc), Profile::Public), Allowed);
        assert_eq!(
            coverage(Some(&pc), Profile::Domain),
            Blocked,
            "no Domain rule"
        );
        // TCP only, another port, another profile, disabled: none lets mDNS in.
        for r in [
            rule(true, 6, "*", 2),
            rule(true, 17, "80", 2),
            rule(true, 17, "*", 4),
            Rule {
                enabled: false,
                ..rule(true, 17, "*", 2)
            },
        ] {
            assert_eq!(
                coverage(Some(&all_on(vec![r.clone()])), private),
                Blocked,
                "{r:?}"
            );
        }
        assert_eq!(
            coverage(Some(&all_on(vec![rule(true, 256, "*", 2)])), private),
            Allowed
        );
        // A block rule wins, also one for every program.
        let blocked = all_on(vec![rule(true, 17, "*", 2), rule(false, 17, "5353", 2)]);
        assert_eq!(coverage(Some(&blocked), private), Blocked);
        let everyone = all_on(vec![
            rule(true, 17, "*", 2),
            Rule {
                own: false,
                ..rule(false, 256, "*", 2)
            },
        ]);
        assert_eq!(coverage(Some(&everyone), private), Blocked);
        // An allow rule for every program does not count as this program's.
        let others = all_on(vec![Rule {
            own: false,
            ..rule(true, 17, "*", 2)
        }]);
        assert_eq!(coverage(Some(&others), private), Blocked);
        // Firewall off, block-all, default allow, unreadable.
        let mut off = all_on(vec![]);
        off.profiles[1].enabled = false;
        assert_eq!(coverage(Some(&off), private), Off);
        let mut all = pc;
        all.profiles[1].block_all = true;
        assert_eq!(coverage(Some(&all), private), Blocked);
        let mut open = all_on(vec![]);
        open.profiles[1].default_allow = true;
        assert_eq!(coverage(Some(&open), private), Allowed);
        assert_eq!(coverage(None, private), Unknown);
        let missing = Rules {
            profiles: vec![fw(Profile::Public, true)],
            rules: vec![],
        };
        assert_eq!(coverage(Some(&missing), private), Unknown);
        assert!(Blocked.suggests_fix() && Unknown.suggests_fix());
        assert!(!Allowed.suggests_fix() && !Off.suggests_fix());
    }

    #[test]
    fn the_check_output_parses_as_on_the_users_pc() {
        let out = br#"{"profiles":{"InterfaceIndex":16,"Name":"SecuDrome 2","Category":"Private"},
            "firewall":[{"type":1,"enabled":true,"blockAll":false,"defaultIn":0},
                        {"type":2,"enabled":true,"blockAll":false,"defaultIn":0},
                        {"type":4,"enabled":true,"blockAll":false,"defaultIn":0}],
            "rules":[{"enabled":true,"action":1,"own":true,"protocol":17,"ports":"*","profiles":6},
                     {"enabled":true,"action":1,"own":true,"protocol":6,"ports":"*","profiles":6}]}"#;
        let check = parse_check(out).unwrap();
        assert_eq!(check.networks.len(), 1);
        let rules = check.rules.as_ref().unwrap();
        assert_eq!(rules.profiles.len(), 3);
        assert_eq!(rules.rules.len(), 2);
        assert_eq!(pick_for(&check).map(|(_, c)| c), Some(Coverage::Allowed));
        // One rule comes back as an object, none as null or missing.
        let one = br#"{"profiles":[],"firewall":[{"type":2,"enabled":false,"blockAll":false,"defaultIn":0}],
            "rules":{"enabled":true,"action":0,"own":true,"protocol":17,"ports":"*","profiles":2}}"#;
        let check = parse_check(one).unwrap();
        assert_eq!(check.rules.unwrap().rules.len(), 1);
        let none = br#"{"profiles":[],"firewall":[{"type":2,"enabled":true,"blockAll":false,"defaultIn":0}],"rules":null}"#;
        assert_eq!(parse_check(none).unwrap().rules.unwrap().rules, vec![]);
    }

    #[test]
    fn hostile_check_output_falls_back_to_unknown_or_is_refused() {
        assert!(parse_check(b"nope").is_err());
        assert!(parse_check(&vec![b' '; MAX_PROFILE_OUTPUT + 1]).is_err());
        // Unreadable rules, a malformed profile state, or no state at all: rules unknown.
        for out in [
            &br#"{"profiles":[],"rulesError":"unreadable"}"#[..],
            br#"{"profiles":[],"firewall":[{"type":2,"enabled":"yes","blockAll":false,"defaultIn":0}]}"#,
            br#"{"profiles":[],"firewall":[{"type":9,"enabled":true,"blockAll":false,"defaultIn":0}]}"#,
            br#"{"profiles":[]}"#,
        ] {
            assert_eq!(parse_check(out).unwrap().rules, None, "{}", String::from_utf8_lossy(out));
        }
        // Bad rules are skipped, the list is capped, huge port lists do not match.
        let many = vec![
            r#"{"enabled":true,"action":1,"own":true,"protocol":17,"ports":"*","profiles":2}"#;
            500
        ]
        .join(",");
        let bad = r#"{"enabled":true,"action":7,"own":true,"protocol":17,"ports":"*","profiles":2},
            {"enabled":true,"action":1,"own":true,"protocol":99999,"ports":"*","profiles":2},
            {"enabled":1,"action":1,"own":true,"protocol":17,"ports":"*","profiles":2}"#;
        let out = format!(
            r#"{{"profiles":[],"firewall":[{{"type":2,"enabled":true,"blockAll":false,"defaultIn":0}}],"rules":[{bad},{many}]}}"#
        );
        let rules = parse_check(out.as_bytes()).unwrap().rules.unwrap();
        assert_eq!(rules.rules.len(), MAX_RULES - 3);
        let long = format!("{}5353", "1,".repeat(600));
        let out = format!(
            r#"{{"profiles":[],"firewall":[{{"type":2,"enabled":true,"blockAll":false,"defaultIn":0}}],"rules":[{{"enabled":true,"action":1,"own":true,"protocol":17,"ports":"{long}","profiles":2}}]}}"#
        );
        let rules = parse_check(out.as_bytes()).unwrap().rules.unwrap();
        assert_eq!(coverage(Some(&rules), Profile::Private), Coverage::Blocked);
    }

    #[test]
    fn a_probe_says_when_the_firewall_is_not_to_blame() {
        let network = |profile| NetProfile {
            if_index: 16,
            network: "SecuDrome 2".into(),
            profile,
        };
        let lines = |check: Check| {
            let out = Mutex::new(Vec::new());
            sink_check(&|_, l: String| out.lock().unwrap().push(l), &Ok(check));
            out.into_inner().unwrap()
        };
        let allowed = Check {
            networks: vec![network(Profile::Private)],
            rules: Some(all_on(vec![rule(true, 17, "*", 6)])),
        };
        let said = lines(allowed);
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(
            said[2].contains("adapter, its driver or the router"),
            "{said:?}"
        );
        // Blocked somewhere, or rules unknown: no such line.
        let blocked = Check {
            networks: vec![network(Profile::Private), network(Profile::Public)],
            rules: Some(all_on(vec![rule(true, 17, "*", 2)])),
        };
        assert_eq!(lines(blocked).len(), 2);
        let unknown = Check {
            networks: vec![network(Profile::Private)],
            rules: None,
        };
        assert_eq!(lines(unknown).len(), 2);
    }

    #[test]
    fn the_check_script_inserts_nothing() {
        assert!(CHECK_SCRIPT.contains("$env:FMU_PROGRAM"));
        assert!(!CHECK_SCRIPT.contains('{') || !CHECK_SCRIPT.contains("{PROGRAM}"));
        assert_eq!(PROGRAM_ENV, "FMU_PROGRAM");
    }
}
