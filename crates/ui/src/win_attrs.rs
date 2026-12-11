//! Windows attributes (read-only, hidden, system, archive) in letters and in plain words,
//! shared by the Attributes column and Properties.
//!
//! Windows ignores the read-only flag on a folder: Explorer sets it to mark a customized
//! folder (a `desktop.ini` giving it a translated name or its own icon). So for folders the
//! flag is shown as `C` and explained as such, never as "read-only".

const READ_ONLY: u32 = 0x1;
const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
const ARCHIVE: u32 = 0x20;

/// `RHSA` with `-` where clear; a folder's read-only flag is `C` (customized folder).
pub(crate) fn letters(bits: u32, folder: bool) -> String {
    let first = if folder { 'C' } else { 'R' };
    [
        (READ_ONLY, first),
        (HIDDEN, 'H'),
        (SYSTEM, 'S'),
        (ARCHIVE, 'A'),
    ]
    .into_iter()
    .map(|(b, c)| if bits & b != 0 { c } else { '-' })
    .collect()
}

/// The set flags in words, for a cell tooltip: `Read-only, Archive`.
pub(crate) fn words(bits: u32, folder: bool) -> String {
    let read_only = if folder {
        "Customized folder (it has its own name or icon; the folder is not read-only)"
    } else {
        "Read-only"
    };
    let set: Vec<&str> = [
        (READ_ONLY, read_only),
        (HIDDEN, "Hidden"),
        (SYSTEM, "System"),
        (ARCHIVE, "Archive"),
    ]
    .into_iter()
    .filter(|(b, _)| bits & b != 0)
    .map(|(_, w)| w)
    .collect();
    if set.is_empty() {
        "No attributes set".to_string()
    } else {
        set.join(", ")
    }
}

/// The header tooltip of the Attributes column.
pub(crate) const HELP: &str = "Windows file attributes (local disks on Windows and SMB shares):\n\
R  read-only: the file cannot be changed until this is turned off\n\
C  customized folder: Windows shows its own name or icon for it. Windows marks such \
folders read-only, but that does not protect the folder: its contents can still be changed\n\
H  hidden: not shown unless hidden items are shown\n\
S  system: needed by Windows or a program\n\
A  archive: changed since the last backup, for backup programs\n\
-  not set";

/// One line of the Properties Attributes section.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub label: &'static str,
    /// `Yes` / `No`.
    pub on: bool,
    /// What it means for this item, in plain words.
    pub explain: &'static str,
}

/// Read-only and Hidden always; System and Archive when set.
pub(crate) fn lines(bits: u32, folder: bool) -> Vec<Line> {
    let mut out = Vec::with_capacity(4);
    out.push(match (folder, bits & READ_ONLY != 0) {
        (true, true) => Line {
            label: "Read-only",
            on: false,
            explain: "Windows puts a read-only mark on this folder just because it has its \
own name or icon. The mark does not protect anything: you can still add, change and \
delete items in it.",
        },
        (true, false) => Line {
            label: "Read-only",
            on: false,
            explain: "Folders are never read-only on Windows; what may be changed depends \
on Access below.",
        },
        (false, true) => Line {
            label: "Read-only",
            on: true,
            explain: "The file can be opened but not changed until this mark is turned off. \
Moving it to the Recycle Bin still works.",
        },
        (false, false) => Line {
            label: "Read-only",
            on: false,
            explain: "The file can be changed, if Access below allows it.",
        },
    });
    let hidden = bits & HIDDEN != 0;
    out.push(Line {
        label: "Hidden",
        on: hidden,
        explain: if hidden {
            "Not shown unless hidden items are shown."
        } else {
            "Shown in folder listings."
        },
    });
    if bits & SYSTEM != 0 {
        out.push(Line {
            label: "System",
            on: true,
            explain: "Windows or a program relies on this item; changing it could cause \
problems.",
        });
    }
    if bits & ARCHIVE != 0 {
        out.push(Line {
            label: "Archive",
            on: true,
            explain: "Changed since the last backup. Backup programs use this; it does not \
limit anything.",
        });
    }
    out
}

/// The file's read-only flag is set (a folder's never counts).
pub(crate) fn file_read_only(bits: u32, folder: bool) -> bool {
    !folder && bits & READ_ONLY != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_show_c_for_the_read_only_flag() {
        assert_eq!(letters(0x1 | 0x20, false), "R--A");
        assert_eq!(letters(0x1, true), "C---");
        assert_eq!(letters(0, true), "----");
        assert_eq!(letters(0x27, false), "RHSA");
    }

    #[test]
    fn words_never_call_a_folder_read_only() {
        assert_eq!(words(0x1 | 0x20, false), "Read-only, Archive");
        assert!(words(0x1, true).starts_with("Customized folder"));
        assert!(words(0x1, true).contains("not read-only"));
        assert_eq!(words(0, false), "No attributes set");
    }

    #[test]
    fn properties_lines_explain_the_folder_mark() {
        let folder = lines(0x1, true);
        assert_eq!(folder.len(), 2);
        assert_eq!(folder[0].label, "Read-only");
        assert!(!folder[0].on, "a folder is not read-only");
        assert!(folder[0].explain.contains("own name"));
        let file = lines(0x1 | 0x2 | 0x4 | 0x20, false);
        assert_eq!(
            file.iter().map(|l| (l.label, l.on)).collect::<Vec<_>>(),
            vec![
                ("Read-only", true),
                ("Hidden", true),
                ("System", true),
                ("Archive", true)
            ]
        );
        assert!(file_read_only(0x1, false));
        assert!(!file_read_only(0x1, true));
    }
}
