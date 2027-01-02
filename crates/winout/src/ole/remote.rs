//! Dragging files without a path: a data object that offers names (`FileGroupDescriptorW`)
//! and contents (`FileContents`, one `IStream` per file).
//!
//! Listing a folder or reading a file on a phone takes long, and the window's thread must
//! never wait for it. So the data object and its streams are made on a thread of their own in
//! the multithreaded apartment ([`serve`]) and are not agile: whoever calls them, also through
//! the window's thread, COM runs the call on its own threads in this process. The object
//! supports asynchronous copies, so Explorer asks after the drag has returned.
//!
//! Folders are listed once the button is released. Whoever asks before that, while hovering,
//! hears only what is dragged, so nothing is read for a drag that is given up.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use fm_dragout::remote::{Contents, List, Progress, RemoteItem, checked_tree};
use fm_dragout::{DragError, Outcome};
use windows::Win32::Foundation::{
    DATA_S_SAMEFORMATETC, DV_E_FORMATETC, DV_E_LINDEX, DV_E_TYMED, E_FAIL, E_NOTIMPL,
    OLE_E_ADVISENOTSUPPORTED, S_FALSE, S_OK, STG_E_ACCESSDENIED, STG_E_INVALIDFUNCTION,
    STG_E_INVALIDPOINTER, STG_E_READFAULT,
};
use windows::Win32::System::Com::Marshal::CoMarshalInterThreadInterfaceInStream;
use windows::Win32::System::Com::StructuredStorage::CoGetInterfaceAndReleaseStream;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, DATADIR_GET, DVASPECT_CONTENT, FORMATETC,
    IAdviseSink, IBindCtx, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA,
    ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STGMEDIUM,
    STGMEDIUM_0, STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
    TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::UI::Shell::{
    CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, IDataObjectAsyncCapability,
    IDataObjectAsyncCapability_Impl, SHCreateStdEnumFmtEtc,
};
use windows::core::{BOOL, HRESULT, Interface, Ref, Result, implement};

/// How long the window's thread waits for the data object to be made (nothing is read for it).
const MAKE: Duration = Duration::from_secs(5);
const COPY_BUFFER: usize = 256 * 1024;

/// The contents of one file, for the receiver to read. Lives in the multithreaded apartment.
#[implement(IStream, Agile = false)]
struct File {
    contents: Mutex<Contents>,
    /// Keeps the apartment in place while a receiver holds the stream.
    alive: Arc<()>,
}

impl File_Impl {
    fn contents(&self) -> std::sync::MutexGuard<'_, Contents> {
        self.contents.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ISequentialStream_Impl for File_Impl {
    fn Read(&self, to: *mut c_void, len: u32, read: *mut u32) -> HRESULT {
        // SAFETY: COM passes a valid or null out pointer.
        let read = unsafe { read.as_mut() };
        if to.is_null() {
            return STG_E_INVALIDPOINTER;
        }
        // Zeroed first: the caller's buffer may be uninitialised.
        // SAFETY: the caller guarantees `len` writable bytes at `to`, used by nobody else
        // during the call.
        let buf = unsafe {
            ptr::write_bytes(to.cast::<u8>(), 0, len as usize);
            std::slice::from_raw_parts_mut(to.cast::<u8>(), len as usize)
        };
        let got = self.contents().read(buf);
        if let Some(read) = read {
            *read = got
                .as_ref()
                .map_or(0, |n| u32::try_from(*n).unwrap_or(u32::MAX));
        }
        match got {
            Ok(n) if n == len as usize => S_OK,
            Ok(_) => S_FALSE,
            Err(_) => STG_E_READFAULT,
        }
    }

    fn Write(&self, _from: *const c_void, _len: u32, _written: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for File_Impl {
    fn Seek(&self, by: i64, origin: STREAM_SEEK, now: *mut u64) -> Result<()> {
        let mut contents = self.contents();
        let base = match origin {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => contents.position(),
            STREAM_SEEK_END => contents.size().ok_or(STG_E_INVALIDFUNCTION)?,
            _ => return Err(STG_E_INVALIDFUNCTION.into()),
        };
        let to = base.checked_add_signed(by).ok_or(STG_E_INVALIDFUNCTION)?;
        contents.seek(to);
        // SAFETY: COM passes a valid or null out pointer.
        if let Some(now) = unsafe { now.as_mut() } {
            *now = to;
        }
        Ok(())
    }

    fn SetSize(&self, _size: u64) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn CopyTo(&self, to: Ref<IStream>, len: u64, read: *mut u64, written: *mut u64) -> Result<()> {
        let to = to.ok()?;
        let mut buf = vec![0u8; COPY_BUFFER];
        let (mut left, mut done) = (len, 0u64);
        while left > 0 {
            let want = usize::try_from(left).map_or(COPY_BUFFER, |n| n.min(COPY_BUFFER));
            let part = buf.get_mut(..want).unwrap_or_default();
            let got = self.contents().read(part).map_err(|_| STG_E_READFAULT)?;
            let mut rest = part.get(..got).unwrap_or_default();
            while !rest.is_empty() {
                let mut n = 0u32;
                // SAFETY: `rest` is readable for its length (at most `COPY_BUFFER`) and `n` is
                // a valid out pointer for the call.
                unsafe { to.Write(rest.as_ptr().cast(), rest.len() as u32, Some(&raw mut n)) }
                    .ok()?;
                match rest.get(n as usize..) {
                    Some(after) if n > 0 => rest = after,
                    _ => return Err(E_FAIL.into()),
                }
            }
            done += got as u64;
            left -= got as u64;
            if got < want {
                break;
            }
        }
        for out in [read, written] {
            // SAFETY: COM passes valid or null out pointers.
            if let Some(out) = unsafe { out.as_mut() } {
                *out = done;
            }
        }
        Ok(())
    }

    fn Commit(&self, _flags: &STGC) -> Result<()> {
        Ok(())
    }

    fn Revert(&self) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }

    fn LockRegion(&self, _at: u64, _len: u64, _kind: &LOCKTYPE) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }

    fn UnlockRegion(&self, _at: u64, _len: u64, _kind: u32) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }

    fn Stat(&self, out: *mut STATSTG, _flag: &STATFLAG) -> Result<()> {
        // SAFETY: COM passes a valid or null out pointer.
        let out = unsafe { out.as_mut() }.ok_or(STG_E_INVALIDPOINTER)?;
        *out = STATSTG {
            r#type: STGTY_STREAM.0 as u32,
            cbSize: self.contents().size().unwrap_or(0),
            ..Default::default()
        };
        Ok(())
    }

    fn Clone(&self) -> Result<IStream> {
        Ok(File {
            contents: Mutex::new(self.contents().another()),
            alive: Arc::clone(&self.alive),
        }
        .into())
    }
}

/// An interface pointer packed for another thread, which unpacks it exactly once.
struct Packed(IStream);

// SAFETY: this is the stream made by `CoMarshalInterThreadInterfaceInStream`, whose purpose is
// to be passed to one other thread; the sender gives it up.
unsafe impl Send for Packed {}

/// What is offered: the items and their descriptor block.
struct Offer {
    items: Vec<RemoteItem>,
    names: Vec<u8>,
}

impl Offer {
    fn new(items: Vec<RemoteItem>) -> Self {
        let names = crate::descriptors::group(&items);
        Self { items, names }
    }
}

/// The thread of the multithreaded apartment: makes the data object, hands it to the window's
/// thread and keeps the apartment until the object and its last stream are gone.
fn serve(
    top: Vec<RemoteItem>,
    list: Option<List>,
    dropped: Arc<AtomicBool>,
    reply: &Sender<Result<Packed>>,
    progress: &Progress,
) {
    // SAFETY: this thread was just started and has no apartment yet; it leaves the one it
    // enters at the end, after the last use.
    if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
        let _ = reply.send(Err(e));
        progress.finish();
        return;
    }
    let alive = Arc::new(());
    let made = make(top, list, dropped, progress, &alive);
    let _ = reply.send(made);
    while Arc::strong_count(&alive) > 1 {
        std::thread::sleep(Duration::from_millis(200));
    }
    progress.finish();
    // SAFETY: pairs the successful call above; nothing of this apartment is left.
    unsafe { CoUninitialize() };
}

fn make(
    top: Vec<RemoteItem>,
    list: Option<List>,
    dropped: Arc<AtomicBool>,
    progress: &Progress,
    alive: &Arc<()>,
) -> Result<Packed> {
    // SAFETY: both names are NUL-terminated constants.
    let (descriptor, contents) = unsafe {
        (
            RegisterClipboardFormatW(CFSTR_FILEDESCRIPTORW),
            RegisterClipboardFormatW(CFSTR_FILECONTENTS),
        )
    };
    let id = |n: u32| u16::try_from(n).ok().filter(|n| *n != 0).ok_or(E_FAIL);
    let data: IDataObject = Promises {
        top: Arc::new(Offer::new(top)),
        list,
        all: Mutex::new(None),
        dropped,
        descriptor: id(descriptor)?,
        contents: id(contents)?,
        asynchronous: AtomicBool::new(true),
        running: AtomicBool::new(false),
        progress: progress.clone(),
        alive: Arc::clone(alive),
    }
    .into();
    // SAFETY: `data` is a live object of this apartment and the id is its interface's.
    unsafe { CoMarshalInterThreadInterfaceInStream(&IDataObject::IID, &data) }.map(Packed)
}

/// The data object. Dropping it ends [`serve`].
#[implement(IDataObject, IDataObjectAsyncCapability, Agile = false)]
struct Promises {
    /// The dragged items themselves.
    top: Arc<Offer>,
    /// Lists the folders among them, if there are any.
    list: Option<List>,
    /// The result of `list`, or that it failed.
    all: Mutex<Option<std::result::Result<Arc<Offer>, HRESULT>>>,
    dropped: Arc<AtomicBool>,
    descriptor: u16,
    contents: u16,
    asynchronous: AtomicBool,
    running: AtomicBool,
    progress: Progress,
    alive: Arc<()>,
}

fn format(id: u16, tymed: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: id,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: tymed as u32,
    }
}

impl Promises_Impl {
    /// The requested format when it is offered.
    ///
    /// # Safety
    /// `wanted` must be null or point to a valid `FORMATETC`.
    unsafe fn check(&self, wanted: *const FORMATETC) -> Result<FORMATETC> {
        // SAFETY: the caller guarantees a null or valid pointer.
        let f = *unsafe { wanted.as_ref() }.ok_or(DV_E_FORMATETC)?;
        let kind = match f.cfFormat {
            id if id == self.descriptor => TYMED_HGLOBAL.0,
            id if id == self.contents => TYMED_ISTREAM.0,
            _ => return Err(DV_E_FORMATETC.into()),
        };
        if f.dwAspect & DVASPECT_CONTENT.0 == 0 {
            return Err(DV_E_FORMATETC.into());
        }
        if f.tymed & kind as u32 == 0 {
            return Err(DV_E_TYMED.into());
        }
        Ok(f)
    }

    /// What is offered now. Takes as long as listing the folders, once.
    fn offer(&self) -> Result<Arc<Offer>> {
        let Some(list) = self.list.as_ref() else {
            return Ok(Arc::clone(&self.top));
        };
        if !self.dropped.load(Ordering::Acquire) {
            return Ok(Arc::clone(&self.top));
        }
        // Others that ask meanwhile wait for the same answer.
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        let known = all.get_or_insert_with(|| {
            let listed = list()
                .map_err(|e| e.to_string())
                .and_then(|l| checked_tree(&self.top.items, l).map_err(|e| e.to_string()));
            match listed {
                Ok(items) => Ok(Arc::new(Offer::new(items))),
                Err(why) => {
                    self.progress.failed("folders", &why);
                    Err(STG_E_READFAULT)
                }
            }
        });
        Ok(known.as_ref().map(Arc::clone).map_err(|e| *e)?)
    }

    /// The contents of file `index`; nothing is read for it yet. The dragged items have the
    /// same index before and after the folders were listed.
    fn stream(&self, index: i32) -> Result<IStream> {
        let offer = self.offer()?;
        // A receiver that takes one file may leave the index out.
        let index = match index {
            -1 if offer.items.len() == 1 => 0,
            n => usize::try_from(n).map_err(|_| DV_E_LINDEX)?,
        };
        let item = offer.items.get(index).filter(|i| !i.folder);
        let item = item.ok_or(DV_E_LINDEX)?.clone();
        Ok(File {
            contents: Mutex::new(Contents::new(item, self.progress.clone())),
            alive: Arc::clone(&self.alive),
        }
        .into())
    }
}

impl IDataObject_Impl for Promises_Impl {
    fn GetData(&self, wanted: *const FORMATETC) -> Result<STGMEDIUM> {
        // SAFETY: COM passes a valid `FORMATETC` pointer (or null, which `check` rejects).
        let wanted = unsafe { self.check(wanted)? };
        if wanted.cfFormat == self.descriptor {
            return super::global(&self.offer()?.names);
        }
        Ok(STGMEDIUM {
            tymed: TYMED_ISTREAM.0 as u32,
            u: STGMEDIUM_0 {
                pstm: ManuallyDrop::new(Some(self.stream(wanted.lindex)?)),
            },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }

    fn GetDataHere(&self, _format: *const FORMATETC, _medium: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, wanted: *const FORMATETC) -> HRESULT {
        // SAFETY: COM passes a valid `FORMATETC` pointer (or null, which `check` rejects).
        match unsafe { self.check(wanted) } {
            Ok(_) => S_OK,
            Err(e) => e.code(),
        }
    }

    fn GetCanonicalFormatEtc(&self, _in: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
        // SAFETY: COM passes a valid output pointer (or null, which is skipped).
        if let Some(out) = unsafe { out.as_mut() } {
            out.ptd = ptr::null_mut();
        }
        DATA_S_SAMEFORMATETC
    }

    fn SetData(&self, _f: *const FORMATETC, _m: *const STGMEDIUM, _release: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let offered = [
            format(self.descriptor, TYMED_HGLOBAL.0),
            format(self.contents, TYMED_ISTREAM.0),
        ];
        // SAFETY: the slice is valid for the call; the shell copies the formats.
        unsafe { SHCreateStdEnumFmtEtc(&offered) }
    }

    fn DAdvise(&self, _f: *const FORMATETC, _advf: u32, _sink: Ref<IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _connection: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

impl IDataObjectAsyncCapability_Impl for Promises_Impl {
    fn SetAsyncMode(&self, on: BOOL) -> Result<()> {
        self.asynchronous.store(on.as_bool(), Ordering::Relaxed);
        Ok(())
    }

    fn GetAsyncMode(&self) -> Result<BOOL> {
        Ok(self.asynchronous.load(Ordering::Relaxed).into())
    }

    fn StartOperation(&self, _reserved: Ref<IBindCtx>) -> Result<()> {
        self.running.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn InOperation(&self) -> Result<BOOL> {
        Ok(self.running.load(Ordering::Relaxed).into())
    }

    fn EndOperation(
        &self,
        _result: HRESULT,
        _reserved: Ref<IBindCtx>,
        _effects: u32,
    ) -> Result<()> {
        self.running.store(false, Ordering::Relaxed);
        self.progress.finish();
        Ok(())
    }
}

/// The data object for `top`, for use on the calling thread, where OLE is initialised.
fn promise(
    top: Vec<RemoteItem>,
    list: Option<List>,
    dropped: Arc<AtomicBool>,
    progress: Progress,
) -> std::result::Result<IDataObject, DragError> {
    let system = |why: String| DragError::System(why);
    let (reply, made) = channel();
    std::thread::Builder::new()
        .name("fm-dragout-read".into())
        .spawn(move || serve(top, list, dropped, &reply, &progress))
        .map_err(|e| system(e.to_string()))?;
    let packed = made
        .recv_timeout(MAKE)
        .map_err(|_| system("the files could not be offered".into()))?
        .map_err(|e| system(e.to_string()))?;
    // SAFETY: the packed interface is an `IDataObject` and is unpacked once, here; the call
    // releases the packing stream, so its own reference must not be released again.
    unsafe { CoGetInterfaceAndReleaseStream(&*ManuallyDrop::new(packed.0)) }
        .map_err(|e| system(e.to_string()))
}

/// Runs the drag; same rules as [`super::run`]. A receiver may go on reading after it
/// returned, until `progress` is over.
pub fn run(
    top: Vec<RemoteItem>,
    list: Option<List>,
    progress: Progress,
) -> std::result::Result<Outcome, DragError> {
    // Not undone: this thread's link to the data object is used after the drag. OLE counts
    // the calls and the process's end settles them.
    super::initialise()?;
    let dropped = Arc::new(AtomicBool::new(false));
    let data = promise(top, list, Arc::clone(&dropped), progress)?;
    // SAFETY: OLE is initialised on this thread, above.
    unsafe { super::drag(&data, false, dropped) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::thread::ThreadId;
    use std::time::Instant;
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::ReleaseStgMedium;
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

    const DATA: &[u8] = b"0123456789";

    fn read(stream: &IStream, len: usize) -> (HRESULT, Vec<u8>) {
        let (mut buf, mut got) = (vec![0u8; len], 0u32);
        // SAFETY: `buf` has `len` writable bytes and `got` is a valid out pointer.
        let hr = unsafe { stream.Read(buf.as_mut_ptr().cast(), len as u32, Some(&raw mut got)) };
        buf.truncate(got as usize);
        (hr, buf)
    }

    /// What Explorer does, from a window's thread: names first, then contents, which must be
    /// read on another thread and only when asked for.
    #[test]
    fn contents_are_read_off_the_windows_thread_and_outlive_the_data_object() {
        let readers: Arc<Mutex<Vec<ThreadId>>> = Arc::default();
        let seen = Arc::clone(&readers);
        let item = RemoteItem {
            name: "a.jpg".into(),
            folder: false,
            size: Some(DATA.len() as u64),
            modified: None,
            open: Arc::new(move |from| {
                seen.lock().expect("lock").push(std::thread::current().id());
                let rest = DATA.get(from as usize..).unwrap_or_default();
                Ok(Box::new(rest) as Box<dyn Read + Send>)
            }),
        };
        let progress = Progress::new(|| {});
        super::super::initialise().expect("ole");
        let dropped = Arc::new(AtomicBool::new(true));
        let data = promise(vec![item], None, dropped, progress.clone()).expect("data object");
        // SAFETY: constants, and live objects and local out pointers throughout.
        unsafe {
            let id = |name| RegisterClipboardFormatW(name) as u16;
            let named = format(id(CFSTR_FILEDESCRIPTORW), TYMED_HGLOBAL.0);
            let mut names = data.GetData(&raw const named).expect("names");
            ReleaseStgMedium(&raw mut names);
            let mut wanted = format(id(CFSTR_FILECONTENTS), TYMED_ISTREAM.0);
            wanted.lindex = 1;
            assert!(
                data.GetData(&raw const wanted).is_err(),
                "there is one file"
            );
            wanted.lindex = 0;
            let mut medium = data.GetData(&raw const wanted).expect("contents");
            let stream = (*medium.u.pstm).clone().expect("stream");
            ReleaseStgMedium(&raw mut medium);
            assert!(readers.lock().expect("lock").is_empty(), "read too early");

            let asynchronous: IDataObjectAsyncCapability = data.cast().expect("interface");
            assert!(asynchronous.GetAsyncMode().expect("mode").as_bool());
            drop(asynchronous);
            drop(data);

            assert_eq!(read(&stream, 4), (S_OK, b"0123".to_vec()));
            stream.Seek(8, STREAM_SEEK_SET, None).expect("seek");
            assert_eq!(read(&stream, 4), (S_FALSE, b"89".to_vec()));
            let mut stat = STATSTG::default();
            stream.Stat(&raw mut stat, STATFLAG(1)).expect("stat");
            assert_eq!(stat.cbSize, DATA.len() as u64);
            assert!(!progress.is_over(), "a stream is still out");
            drop(stream);
        }
        let until = Instant::now() + Duration::from_secs(10);
        while !progress.is_over() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(progress.is_over());
        let readers = readers.lock().expect("lock");
        assert!(!readers.is_empty());
        assert!(readers.iter().all(|id| *id != std::thread::current().id()));
    }

    /// Every open and read takes as long as on a busy phone.
    struct Slow(&'static [u8], Duration);

    impl Read for Slow {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            std::thread::sleep(self.1);
            self.0.read(buf)
        }
    }

    /// Ends with an error after the first bytes, like a phone that is unplugged.
    struct Unplugged(bool);

    impl Read for Unplugged {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                return Err(std::io::Error::other("the phone was disconnected"));
            }
            let n = buf.len().min(4);
            buf.iter_mut().take(n).for_each(|b| *b = b'x');
            Ok(n)
        }
    }

    type Taken = Vec<(HRESULT, Vec<u8>)>;

    /// What Explorer does after the drop, from another apartment: take every file.
    fn take(packed: Packed, files: i32) -> Result<Taken> {
        // SAFETY: a new thread without an apartment; the one entered is left at the end, after
        // every object was released. The packed interface is an `IDataObject`, unpacked once;
        // the rest are live objects, constants and local out pointers.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let taken = (|| {
                let data: IDataObject =
                    CoGetInterfaceAndReleaseStream(&*ManuallyDrop::new(packed.0))?;
                let operation: IDataObjectAsyncCapability = data.cast()?;
                operation.StartOperation(None)?;
                let id = RegisterClipboardFormatW(CFSTR_FILECONTENTS) as u16;
                let mut taken = Vec::new();
                let named = format(
                    RegisterClipboardFormatW(CFSTR_FILEDESCRIPTORW) as u16,
                    TYMED_HGLOBAL.0,
                );
                let mut names = data.GetData(&raw const named)?;
                let counted = GlobalLock(names.u.hGlobal).cast::<u32>().read_unaligned();
                let _ = GlobalUnlock(names.u.hGlobal);
                ReleaseStgMedium(&raw mut names);
                assert_eq!(counted, files as u32, "files named");
                for index in 0..files {
                    let mut wanted = format(id, TYMED_ISTREAM.0);
                    wanted.lindex = index;
                    let mut medium = match data.GetData(&raw const wanted) {
                        Ok(medium) => medium,
                        // A folder has no contents.
                        Err(e) => {
                            taken.push((e.code(), Vec::new()));
                            continue;
                        }
                    };
                    let stream = (*medium.u.pstm).clone().ok_or(E_FAIL)?;
                    ReleaseStgMedium(&raw mut medium);
                    taken.push(read(&stream, 64));
                }
                operation.EndOperation(S_OK, None, 1)?;
                Ok(taken)
            })();
            CoUninitialize();
            taken
        }
    }

    /// The window's thread: offer `items`, then only handle messages until they are taken.
    /// Returns what the receiver got and the longest time a message could have waited.
    fn hand_over(
        items: Vec<RemoteItem>,
        list: Option<List>,
        files: i32,
        progress: &Progress,
    ) -> (Taken, Duration) {
        super::super::initialise().expect("ole");
        let dropped = Arc::new(AtomicBool::new(true));
        let data = promise(items, list, dropped, progress.clone()).expect("data object");
        // SAFETY: `data` is a live object of this thread and the id is its interface's.
        let packed = unsafe { CoMarshalInterThreadInterfaceInStream(&IDataObject::IID, &data) };
        let packed = Packed(packed.expect("packed"));
        let receiver = std::thread::spawn(move || take(packed, files));
        let (began, mut last, mut longest) = (Instant::now(), Instant::now(), Duration::ZERO);
        while !receiver.is_finished() {
            assert!(
                began.elapsed() < Duration::from_secs(30),
                "the files never came"
            );
            let mut message = MSG::default();
            // SAFETY: `message` is a live local; it is dispatched as it was received.
            unsafe {
                while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&raw const message);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
            longest = longest.max(last.elapsed());
            last = Instant::now();
        }
        let taken = receiver.join().expect("receiver").expect("files");
        (taken, longest)
    }

    #[test]
    fn a_slow_phone_does_not_hold_up_the_window() {
        const WAIT: Duration = Duration::from_millis(700);
        let items = ["a.jpg", "b.jpg"].map(|name| RemoteItem {
            name: name.into(),
            folder: false,
            size: Some(DATA.len() as u64),
            modified: None,
            open: Arc::new(|_| {
                std::thread::sleep(WAIT);
                Ok(Box::new(Slow(DATA, WAIT)) as Box<dyn Read + Send>)
            }),
        });
        let progress = Progress::new(|| {});
        let began = Instant::now();
        let (taken, longest) = hand_over(items.to_vec(), None, 2, &progress);
        assert_eq!(taken, vec![(S_FALSE, DATA.to_vec()); 2]);
        assert!(began.elapsed() >= WAIT * 4, "the source was not slow");
        assert!(longest < WAIT / 2, "the window was stuck for {longest:?}");
        assert!(progress.is_over() && progress.take_failures().is_empty());
    }

    #[test]
    fn a_phone_unplugged_half_way_fails_that_file_only() {
        let broken = RemoteItem {
            name: "broken.mp4".into(),
            folder: false,
            size: Some(1000),
            modified: None,
            open: Arc::new(|_| Ok(Box::new(Unplugged(false)) as Box<dyn Read + Send>)),
        };
        let whole = RemoteItem {
            name: "whole.jpg".into(),
            folder: false,
            size: Some(DATA.len() as u64),
            modified: None,
            open: Arc::new(|_| Ok(Box::new(DATA) as Box<dyn Read + Send>)),
        };
        let progress = Progress::new(|| {});
        let (taken, _) = hand_over(vec![broken, whole], None, 2, &progress);
        let results: Vec<HRESULT> = taken.iter().map(|(hr, _)| *hr).collect();
        assert_eq!(results, [STG_E_READFAULT, S_FALSE]);
        assert_eq!(
            progress.take_failures(),
            ["broken.mp4: the phone was disconnected"]
        );
    }

    fn trip() -> (RemoteItem, RemoteItem) {
        let folder = RemoteItem {
            name: "trip".into(),
            folder: true,
            size: None,
            modified: None,
            open: Arc::new(|_| Err(std::io::ErrorKind::IsADirectory.into())),
        };
        let photo = RemoteItem {
            name: "trip\\a.jpg".into(),
            folder: false,
            size: Some(DATA.len() as u64),
            modified: None,
            open: Arc::new(|_| Ok(Box::new(DATA) as Box<dyn Read + Send>)),
        };
        (folder, photo)
    }

    #[test]
    fn listing_a_slow_folder_does_not_hold_up_the_window() {
        const WAIT: Duration = Duration::from_millis(1500);
        let (folder, photo) = trip();
        let all = vec![folder.clone(), photo];
        let list: List = Arc::new(move || {
            std::thread::sleep(WAIT);
            Ok(all.clone())
        });
        let progress = Progress::new(|| {});
        let (taken, longest) = hand_over(vec![folder], Some(list), 2, &progress);
        assert_eq!(taken, [(DV_E_LINDEX, Vec::new()), (S_FALSE, DATA.to_vec())]);
        assert!(longest < WAIT / 3, "the window was stuck for {longest:?}");
        assert!(progress.take_failures().is_empty());
    }

    #[test]
    fn a_folder_is_not_listed_while_the_files_only_hover() {
        let (folder, photo) = trip();
        let all = vec![folder.clone(), photo];
        let listed = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&listed);
        let list: List = Arc::new(move || {
            seen.store(true, Ordering::SeqCst);
            Ok(all.clone())
        });
        super::super::initialise().expect("ole");
        let dropped = Arc::new(AtomicBool::new(false));
        let data = promise(
            vec![folder],
            Some(list),
            Arc::clone(&dropped),
            Progress::new(|| {}),
        )
        .expect("data object");
        // SAFETY: constants, a live object and local out pointers; the block holds a count.
        let count = || unsafe {
            let id = RegisterClipboardFormatW(CFSTR_FILEDESCRIPTORW) as u16;
            let named = format(id, TYMED_HGLOBAL.0);
            let mut names = data.GetData(&raw const named).expect("names");
            let n = GlobalLock(names.u.hGlobal).cast::<u32>().read_unaligned();
            let _ = GlobalUnlock(names.u.hGlobal);
            ReleaseStgMedium(&raw mut names);
            n
        };
        assert_eq!(count(), 1);
        assert!(!listed.load(Ordering::SeqCst), "listed too early");
        dropped.store(true, Ordering::Release);
        assert_eq!(count(), 2);
    }

    #[test]
    fn a_folder_that_cannot_be_listed_is_reported() {
        let (folder, _) = trip();
        let list: List = Arc::new(|| Err(std::io::Error::other("the phone was disconnected")));
        super::super::initialise().expect("ole");
        let progress = Progress::new(|| {});
        let dropped = Arc::new(AtomicBool::new(true));
        let data = promise(vec![folder], Some(list), dropped, progress.clone()).expect("object");
        // SAFETY: a constant, a live object and a local format.
        let got = unsafe {
            let id = RegisterClipboardFormatW(CFSTR_FILEDESCRIPTORW) as u16;
            let named = format(id, TYMED_HGLOBAL.0);
            data.GetData(&raw const named).map(|_| ())
        };
        assert!(got.is_err());
        let said = progress.take_failures();
        assert_eq!(said, ["folders: the phone was disconnected"]);
    }
}
