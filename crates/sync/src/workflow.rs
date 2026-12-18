//! The one-call entry used by the engine: validate, scan both sides, load history, plan.

use std::sync::Arc;

use fm_ops::CancelFlag;
use fm_vfs::{FmError, Vfs};

use crate::plan::{Plan, PlanInput, SnapshotState};
use crate::profile::{Profile, Side, SyncMode};
use crate::scan::{Filter, Scan, ScanLimits, scan};
use crate::snapshot::{Loaded, SnapshotStore};

/// Both sides of a compare, as walked: every file of the folders entered (see [`scan`]).
#[derive(Debug, Default)]
pub struct Scans {
    pub left: Scan,
    pub right: Scan,
}

impl Scans {
    /// Serves a compare of `profile` without walking again: the filter leaves out every
    /// folder the walk skipped. The caller checks the folders and link policy match.
    pub fn serve(&self, profile: &Profile) -> bool {
        Filter::compile(&profile.filters)
            .is_ok_and(|f| self.left.serves(&f) && self.right.serves(&f))
    }
}

/// Compare the two folders of `profile`. Never writes. `progress` gets `(side, entries so far)`.
pub fn compare(
    profile: &Profile,
    left: &Arc<dyn Vfs>,
    right: &Arc<dyn Vfs>,
    store: Option<&SnapshotStore>,
    cancel: &CancelFlag,
    progress: &(dyn Fn(Side, usize) + Sync),
) -> Result<Plan, FmError> {
    let scans = scan_both(profile, left, right, cancel, progress)?;
    plan_from(profile, &scans, left, right, store, cancel)
}

/// Folders one walk lists at a time on `vfs`: a network or phone listing mostly waits for
/// the answer, so more of them overlap there than on a local disk.
fn workers(vfs: &dyn Vfs) -> usize {
    if vfs.is_native_local() {
        crate::scan::LOCAL_WORKERS
    } else {
        crate::scan::REMOTE_WORKERS
    }
}

/// Walk both folders at the same time (a slow network side no longer waits for the local
/// one). Never writes.
pub fn scan_both(
    profile: &Profile,
    left: &Arc<dyn Vfs>,
    right: &Arc<dyn Vfs>,
    cancel: &CancelFlag,
    progress: &(dyn Fn(Side, usize) + Sync),
) -> Result<Scans, FmError> {
    profile.validate()?;
    let filter = Filter::compile(&profile.filters)?;
    let (lu, ru) = (profile.left_uri()?, profile.right_uri()?);
    let shared = Arc::ptr_eq(left, right);
    let side_scan = |vfs: &Arc<dyn Vfs>, uri: &fm_vfs::VfsUri, side: Side| match vfs.stat(uri) {
        // A folder that does not exist yet is an empty side; a run creates it.
        Err(FmError::NotFound(_)) => Ok(Scan {
            missing: true,
            ..Scan::default()
        }),
        _ => {
            let limits = ScanLimits {
                workers: workers(vfs.as_ref()),
                ..ScanLimits::default()
            };
            let res = scan(
                vfs.as_ref(),
                uri,
                &filter,
                profile.symlinks,
                limits,
                cancel,
                &|n| progress(side, n),
            );
            // One side failing stops the other: its walk would be wasted.
            if res.is_err() {
                cancel.cancel();
            }
            res
        }
    };
    // Two folders on one connection are walked one after the other, so the connection
    // never has more than one walk's listings in flight.
    if shared {
        let l = side_scan(left, &lu, Side::Left)?;
        let r = side_scan(right, &ru, Side::Right)?;
        return Ok(Scans { left: l, right: r });
    }
    let (l, r) = std::thread::scope(|scope| {
        let right_walk = std::thread::Builder::new()
            .name("fm-sync-scan-right".into())
            .spawn_scoped(scope, || side_scan(right, &ru, Side::Right));
        let l = side_scan(left, &lu, Side::Left);
        let r = match right_walk {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|_| Err(FmError::backend("sync", "the folder scan stopped"))),
            // No second thread: walk the right side after the left.
            Err(_) => side_scan(right, &ru, Side::Right),
        };
        (l, r)
    });
    // Report the side that really failed, not the one stopped because of it.
    match (l, r) {
        (Err(FmError::Cancelled), Err(e)) | (Err(e), _) | (_, Err(e)) => Err(e),
        (Ok(left), Ok(right)) => Ok(Scans { left, right }),
    }
}

/// Plan from walked folders under the profile's current filters, mode and history. Never
/// writes; reads file contents only when the compare method asks for it.
pub fn plan_from(
    profile: &Profile,
    scans: &Scans,
    left: &Arc<dyn Vfs>,
    right: &Arc<dyn Vfs>,
    store: Option<&SnapshotStore>,
    cancel: &CancelFlag,
) -> Result<Plan, FmError> {
    profile.validate()?;
    let filter = Filter::compile(&profile.filters)?;
    let (lu, ru) = (profile.left_uri()?, profile.right_uri()?);
    let l = scans.left.filtered(&filter);
    let r = scans.right.filtered(&filter);
    if l.missing && r.missing {
        return Err(FmError::NotFound("neither folder exists".into()));
    }
    let source_missing = match profile.source {
        Side::Left => l.missing,
        Side::Right => r.missing,
    };
    if profile.mode != SyncMode::TwoWay && source_missing {
        return Err(FmError::NotFound("the source folder does not exist".into()));
    }
    let (snapshot, state) = match (profile.mode, store) {
        (SyncMode::TwoWay, Some(store)) => {
            match store.load(&profile.id, &lu.to_string(), &ru.to_string())? {
                Loaded::Found(s) => (Some(s), SnapshotState::Used),
                Loaded::Missing => (None, SnapshotState::Missing),
                Loaded::Invalid(why) => (None, SnapshotState::Invalid(why)),
            }
        }
        (SyncMode::TwoWay, None) => (None, SnapshotState::Missing),
        _ => (None, SnapshotState::NotUsed),
    };
    Plan::build(PlanInput {
        profile,
        left: &l,
        right: &r,
        left_vfs: left.as_ref(),
        right_vfs: right.as_ref(),
        snapshot: snapshot.as_ref(),
        snapshot_state: state,
        cancel,
    })
}
