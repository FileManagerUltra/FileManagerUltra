//! `preview.diff.save_patch`: the shown comparison as a unified-diff `.patch` file.

use std::io::Write;
use std::sync::{Arc, Mutex};

use fm_layout::DiffSide;
use fm_vfs::{FmError, Vfs, VfsUri, WriteOpts};

use super::{DiffStatus, Outcome, PaneDiff};
use crate::file_cmds::{object, parse_uri};
use crate::registry::{CommandSpec, Params};

/// Finished writes: the file name on success, the message on failure.
pub(super) type PatchDone = Vec<Result<String, String>>;

fn base(side: &DiffSide) -> String {
    let label = side.label();
    label
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(&label)
        .to_string()
}

fn path_in_patch(side: &DiffSide) -> String {
    match side {
        DiffSide::Rev { rel, .. } | DiffSide::Index { rel, .. } => rel.clone(),
        other => base(other),
    }
}

impl PaneDiff {
    /// File name offered for the patch.
    pub fn patch_name(&self) -> String {
        let (left, right) = (base(&self.state.left), base(&self.state.right));
        if self.is_pair() && left != right {
            format!("{left}-vs-{right}.patch")
        } else {
            format!("{right}.patch")
        }
    }

    /// Folder offered for the patch: next to the file that is being compared (the right side).
    pub fn patch_dir(&self) -> Option<VfsUri> {
        let raw = match &self.state.right {
            DiffSide::File(path) => VfsUri::parse(path).ok()?,
            DiffSide::Uri(raw) => VfsUri::parse(raw).ok()?,
            _ => return None,
        };
        raw.parent()
    }
}

/// `preview.diff.save_patch {uri: string, overwrite?: bool, pane?: number}`
pub(super) fn spec() -> CommandSpec {
    CommandSpec {
        id: "content.diff.save_patch",
        label: "Save Diff as Patch…",
        menu: &["View", "Preview Diff", "Save as Patch…"],
        shortcut: None,
        params: "{uri: string (the .patch file to write), overwrite?: bool, pane?: number}",
        enabled: |s| {
            s.content_pane(&Params::Null)
                .is_ok_and(|pane| s.diffs.panes.get(&pane).is_some_and(|d| d.active))
        },
        run: |s, p: &Params| {
            let map = object(p)?;
            let uri = map
                .and_then(|m| m.get("uri"))
                .ok_or_else(|| FmError::InvalidParams("uri: string required".into()))
                .and_then(parse_uri)?;
            let overwrite = match map.and_then(|m| m.get("overwrite")) {
                None | Some(Params::Null) => false,
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| FmError::InvalidParams("overwrite must be a boolean".into()))?,
            };
            let name = uri
                .file_name()
                .ok_or_else(|| FmError::InvalidParams("uri: must name a file".into()))?
                .to_string();
            let (pane, d) = s.pane_diff_mut(p)?;
            if !d.active {
                return Err(FmError::InvalidParams("the diff is not showing".into()));
            }
            let (old, new) = if d.is_pair() {
                (path_in_patch(&d.state.left), path_in_patch(&d.state.right))
            } else {
                let rel = path_in_patch(&d.state.left);
                (rel.clone(), rel)
            };
            let model = match s.diff_view(pane).map(|v| &v.status) {
                Some(DiffStatus::Ready(o)) => match o.as_ref() {
                    Outcome::Text(m) => m.clone(),
                    Outcome::Binary { .. } => {
                        return Err(FmError::Unsupported("binary files have no text patch"));
                    }
                },
                _ => return Err(FmError::Unsupported("the comparison is not ready yet")),
            };
            if model.identical() {
                return Err(FmError::Unsupported(
                    "the files are identical, so there is nothing to save",
                ));
            }
            if uri.scheme() == fm_vfs::Scheme::Archive {
                return Err(FmError::Unsupported(
                    "a patch cannot be saved inside an archive",
                ));
            }
            let vfs = s.backends.require(&uri)?;
            let text = fm_git::patch::unified(&model, &format!("a/{old}"), &format!("b/{new}"));
            let done = s.diffs.patch_done.clone();
            let lane = crate::backends::lane_for(uri.scheme());
            s.jobs.submit(lane, move |_ctx| {
                let result = write(&*vfs, &uri, text.as_bytes(), overwrite).map(|()| name);
                post(&done, result.map_err(|e| e.to_string()));
                Ok(())
            });
            Ok(())
        },
    }
}

fn post(done: &Arc<Mutex<PatchDone>>, result: Result<String, String>) {
    done.lock().unwrap_or_else(|p| p.into_inner()).push(result);
}

fn write(vfs: &dyn Vfs, uri: &VfsUri, bytes: &[u8], overwrite: bool) -> Result<(), FmError> {
    if !overwrite && vfs.stat(uri).is_ok() {
        return Err(FmError::InvalidParams(
            "a file with that name already exists".into(),
        ));
    }
    let mut out = vfs.open_write(uri, WriteOpts::default())?;
    out.write_all(bytes)?;
    out.flush()?;
    Ok(())
}
