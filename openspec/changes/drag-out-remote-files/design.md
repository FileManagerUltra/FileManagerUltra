# Design

## D1. One description of a dragged item

`fm-dragout` gets `Offer`: local paths (as today), or remote items with a name, a size if known, a modification time and a way to open them. The engine makes it from the payload; the platform crates never see a `Vfs`. A payload that mixes local and remote items is offered as remote items altogether, so a receiver gets one kind.

## D2. Windows: contents through the data object

- Formats: `FileGroupDescriptorW` (names, sizes, times) and `FileContents` (one `IStream` per item). `CF_HDROP` is not offered for remote items: receivers ask for it while hovering and would get paths that do not exist.
- `DoDragDrop` has to run on the window's thread, and COM sends calls on the data object back to that thread. Reading a phone there would freeze the window. Therefore:
  - the data object implements `IDataObjectAsyncCapability`, so Explorer copies after `DoDragDrop` has returned;
  - each `IStream` is created on a worker thread in the multithreaded apartment and is not agile, so its `Read` runs there and not on the window's thread.
- OLE must stay initialised and the data object alive until `EndOperation`; today `run` uninitialises OLE as soon as the drag returns.
- Receivers without asynchronous support read during the drop. The window waits then; the streams still work.
- To prove first, on a real Windows PC: that `Read` does not arrive on the window's thread, and that the window stays usable during a large copy.

## D3. Linux: a copy after the drop

- Only `text/uri-list` is understood everywhere, and it names files that must exist. On a drop, the app copies the items with the normal copy pipeline into an owner-only temporary folder, and answers the receiver once they are complete.
- Cancelling the job, or a failure, answers with an empty list and a notice. No partial file is handed over.
- The source linger (60 s on Wayland) starts when the list has been sent, not at the drop.
- Costs: the file is written twice and needs the space once more in the temporary folder. Free space is checked before the copy.
- To prove first: some receivers ask for the list while hovering (GTK's preload). Before the drop nothing is copied, so the answer waits for the drop. Whether Files (Nautilus) and the desktop (the `ding` extension) on GNOME accept that, and how long they wait, has to be tried. If they do not wait, the fallback is a notice that offers to copy the files to a folder.
- Alternatives: a FUSE mount would give real paths without a second copy, but needs a system component and a new dependency. The XDS protocol exists on X11 only.

## D4. Temporary copies

They reuse `open_cmds::private_temp_dir` (0700, removed on quit, older than a day at start). Receivers copy after they get the list and do not say when they are done, so copies stay until quit.

## D5. Priority

Reading for a drop counts as a file job of the user: folder counts on that phone or server wait, as they do for a copy.

## D6. macOS

`NSFilePromiseProvider` fits D1: the promise is written when the receiver asks. It needs Objective-C calls, so a crate of its own under the same rules as `fm-winout`, and testing on a Mac. Nothing is started before the user approves the `unsafe`.
