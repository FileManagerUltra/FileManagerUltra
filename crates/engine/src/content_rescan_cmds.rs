//! `content.rescan`: scan the folder a Content pane summarises again, past its kept scan
//! (capability `content-pane`).

use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::registry::CommandSpec;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "content.rescan",
        label: "Scan Folder Again",
        menu: &["View", "Scan Folder Again"],
        shortcut: None,
        params: "{pane?: number}",
        enabled: |s| {
            !s.contents.inspections.is_empty()
                || s.contents
                    .slots
                    .values()
                    .any(crate::content_cmds::ContentSlot::shows_finished_folder_scan)
        },
        run: |s, params| {
            if let Some(pane) = object(params)?.and_then(|o| o.get("pane"))
                && pane.as_u64().is_none()
            {
                return Err(FmError::InvalidParams(
                    "pane: unsigned integer required".into(),
                ));
            }
            s.rescan_content(params)
        },
    }]
}

#[cfg(test)]
mod tests {
    use crate::content_cmds::{Body, ContentSlot};
    use crate::registry::Params;
    use crate::session::Session;
    use std::sync::Arc;

    fn folder_doc(recursive: bool, scanning: bool) -> fm_content::Content {
        let fs = fm_testkit::MemFs::new();
        fs.mkdirs_str("/d/sub").expect("dirs");
        let uri = fm_vfs::VfsUri::parse("/d").expect("uri");
        let root = fm_vfs::Vfs::stat(&fs, &uri).expect("stat");
        let mut doc =
            fm_content::dir::summarize(&fs, &root, &fm_content::Limits::default(), recursive)
                .expect("summary");
        doc.scanning = scanning;
        fm_content::Content::Dir(doc)
    }

    #[test]
    fn rescan_fails_without_a_folder_summary() {
        let mut s = Session::new().expect("session");
        assert!(s.dispatch("content.rescan", &Params::Null).is_err());
        assert!(
            s.dispatch("content.rescan", &serde_json::json!({ "pane": "x" }))
                .is_err()
        );
        assert!(
            s.dispatch("content.rescan", &serde_json::json!({ "pane": 999 }))
                .is_err()
        );
    }

    #[test]
    fn only_a_finished_summary_can_be_scanned_again() {
        let mut slot = ContentSlot::new();
        assert!(!slot.shows_finished_folder_scan());
        slot.fixture()
            .body(Body::Static(Arc::new(folder_doc(false, false))));
        assert!(slot.shows_finished_folder_scan(), "also without subfolders");
        slot.fixture()
            .body(Body::Static(Arc::new(folder_doc(true, true))));
        assert!(!slot.shows_finished_folder_scan(), "still scanning");
        slot.fixture()
            .body(Body::Static(Arc::new(folder_doc(true, false))));
        assert!(slot.shows_finished_folder_scan());
    }
}
