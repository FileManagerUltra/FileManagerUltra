//! The `FileGroupDescriptorW` block: a count, then one fixed-size `FILEDESCRIPTORW` per file.
//! Safe code, tested on every OS.

use std::time::{SystemTime, UNIX_EPOCH};

use fm_dragout::remote::RemoteItem;

/// Bytes of one `FILEDESCRIPTORW`.
const ENTRY: usize = 592;
/// Name field, in UTF-16 units with the final NUL.
const NAME: usize = 260;

const FD_ATTRIBUTES: u32 = 0x4;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FD_WRITESTIME: u32 = 0x20;
const FD_FILESIZE: u32 = 0x40;
const FD_PROGRESSUI: u32 = 0x4000;
const FD_UNICODE: u32 = 0x8000_0000;

/// 100 ns steps since 1601.
fn filetime(at: SystemTime) -> Option<u64> {
    let since = at.duration_since(UNIX_EPOCH).ok()?;
    let secs = since.as_secs().checked_add(11_644_473_600)?;
    secs.checked_mul(10_000_000)?
        .checked_add(u64::from(since.subsec_nanos() / 100))
}

/// The block for `items`, whose names were made safe by `fm_dragout::remote::checked` or `checked_tree`.
pub fn group(items: &[RemoteItem]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + items.len() * ENTRY);
    out.extend_from_slice(&u32::try_from(items.len()).unwrap_or(0).to_le_bytes());
    for item in items {
        let written = item.modified.and_then(filetime);
        let mut flags = FD_UNICODE | FD_PROGRESSUI;
        if item.size.is_some() {
            flags |= FD_FILESIZE;
        }
        if written.is_some() {
            flags |= FD_WRITESTIME;
        }
        let mut attributes = 0;
        if item.folder {
            flags |= FD_ATTRIBUTES;
            attributes = FILE_ATTRIBUTE_DIRECTORY;
        }
        out.extend_from_slice(&flags.to_le_bytes());
        // Class id, icon size and position: not given.
        out.extend_from_slice(&[0; 16 + 8 + 8]);
        out.extend_from_slice(&attributes.to_le_bytes());
        // Creation and access time: not given.
        out.extend_from_slice(&[0; 8 + 8]);
        out.extend_from_slice(&written.unwrap_or(0).to_le_bytes());
        let size = item.size.unwrap_or(0);
        out.extend_from_slice(&((size >> 32) as u32).to_le_bytes());
        out.extend_from_slice(&((size & 0xFFFF_FFFF) as u32).to_le_bytes());
        let name = item.name.encode_utf16().take(NAME - 1);
        for unit in name.chain(std::iter::repeat(0)).take(NAME) {
            out.extend_from_slice(&unit.to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn a_block_holds_name_size_and_time_where_windows_looks() {
        let item = |name: &str, size, modified| RemoteItem {
            name: name.into(),
            folder: name == "b",
            size,
            modified,
            open: Arc::new(|_| Err(std::io::ErrorKind::NotFound.into())),
        };
        let day = UNIX_EPOCH + Duration::from_secs(86_400);
        let block = group(&[
            item("é.jpg", Some(5 << 32 | 7), Some(day)),
            item("b", None, None),
        ]);
        assert_eq!(block.len(), 4 + 2 * ENTRY);
        let u32_at = |at: usize| {
            let bytes = block.get(at..at + 4).expect("range");
            u32::from_le_bytes(bytes.try_into().expect("four"))
        };
        assert_eq!(u32_at(0), 2);
        assert_eq!(
            u32_at(4),
            FD_UNICODE | FD_PROGRESSUI | FD_FILESIZE | FD_WRITESTIME
        );
        let time = u64::from(u32_at(4 + 56)) | u64::from(u32_at(4 + 60)) << 32;
        assert_eq!(time, (11_644_473_600 + 86_400) * 10_000_000);
        assert_eq!((u32_at(4 + 64), u32_at(4 + 68)), (5, 7));
        assert_eq!(u32_at(4 + 72), 'é' as u32 | ('.' as u32) << 16);
        let folder = FD_UNICODE | FD_PROGRESSUI | FD_ATTRIBUTES;
        assert_eq!(u32_at(4 + ENTRY), folder);
        assert_eq!(u32_at(4 + ENTRY + 36), FILE_ATTRIBUTE_DIRECTORY);
        assert_eq!(u32_at(4 + 36), 0);
    }
}
