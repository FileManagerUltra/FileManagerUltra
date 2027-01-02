# Design

## D1. One description of a dragged item

`fm-dragout` gets `Offer`: local paths (as today), or remote items with a name, a size if known, a modification time and a way to open them. The engine makes it from the payload; the platform crates never see a `Vfs`. A payload that mixes local and remote items is offered as remote items altogether, so a receiver gets one kind.

## D2. Windows: contents through the data object

- Formats: `FileGroupDescriptorW` (names, sizes, times) and `FileContents` (one `IStream` per item). `CF_HDROP` is not offered for remote items: receivers ask for it while hovering and would get paths that do not exist.
- `DoDragDrop` has to run on the window's thread, and COM sends calls on the data object back to that thread. Reading a phone there would freeze the window. Therefore:
  - the data object implements `IDataObjectAsyncCapability`, so Explorer copies after `DoDragDrop` has returned;
  - the data object and its `IStream`s are created on a worker thread in the multithreaded apartment and are not agile, so listing folders and every `Read` run there and not on the window's thread; `DoDragDrop` gets a proxy.
- OLE must stay initialised and the data object alive until `EndOperation`; today `run` uninitialises OLE as soon as the drag returns.
- Receivers without asynchronous support read during the drop. The window waits then; the streams still work.
- To prove first, on a real Windows PC: that `Read` does not arrive on the window's thread, and that the window stays usable during a large copy.

## D3. Linux: a copy after the drop

- Only `text/uri-list` is understood everywhere, and it names files that must exist. On a drop, the app copies the items with the normal copy pipeline into an owner-only temporary folder, and answers the receiver once they are complete.
- Cancelling the job, or a failure, answers with an empty list and a notice. No partial file is handed over.
- The source linger (60 s on Wayland, 10 s on X11) starts once there is both a drop and a list. A drag started meanwhile does not end it.
- The copy stops when the receiver is gone: its source ended and every pipe it read from is closed.
- Under Xwayland a receiver is entered again just before the drop, and one that refuses until it has the list cannot be served: the drag then ends without a drop.
- Costs: the file is written twice and needs the space once more in the temporary folder. Free space is checked before the copy.
- Receivers wait. Tried on GNOME 50 (Wayland) with a source that answers after 15 s: all seven answered drags delivered the file, four to the desktop folder and three to Documents in a Files window (Nautilus 50). Longer waits were not tried.
- Requests may come before the drop: in five of the seven the list was asked for 0.2 to 0.3 s after the start (Files uses GTK's preload). The test could not tell when the button was released. Every request that comes before the drop is therefore kept open and answered after it, and all open requests get the same answer; a drag that is given up answers them with nothing.
- Alternatives: a FUSE mount would give real paths without a second copy, but needs a system component and a new dependency. The XDS protocol exists on X11 only.

## D4. Temporary copies

They reuse the private folders of `open_cmds` (0700, removed on quit, older than a day at start), but in `/var/tmp`: `/tmp` is kept in memory on many systems, and a few videos would fill it. Receivers copy after they get the list and do not say when they are done, so copies stay until quit.

## D7. Folders

- One walk in the engine lists them, after the drop: the dragged items first, then everything inside, each folder before its contents. At most 100 000 items and 64 levels; a folder that cannot be read fails the whole drop, so nobody gets half a folder unnoticed.
- Links and special files inside a folder are left out and counted in a notice: a link could lead out of the folder or back into it. Names are made safe and unique per folder.
- Linux copies the tree to the temporary folder and hands over only the dragged items.
- Windows names every item with its relative path (at most 259 characters, otherwise the drop fails and names the path). Before the button is released a receiver hears only the dragged items, whose index stays the same afterwards.

## D5. Priority

Reading for a drop counts as a file job of the user: folder counts on that phone or server wait, as they do for a copy.

## D6. macOS

`NSFilePromiseProvider` fits D1: the promise is written when the receiver asks. It needs Objective-C calls, so a crate of its own under the same rules as `fm-winout`, and testing on a Mac. The user approved the `unsafe` on 2027-01-02.

- `fm-macout` uses `objc2`, which the window library already brings. Nearly all calls are safe there; `unsafe` is left for declaring two classes (`NSDraggingSource`, `NSFilePromiseProviderDelegate`), the drag picture, keeping the delegate alive, and handing the completion handler to another thread.
- Dragged items on this computer are file URLs, so every program takes them. Others are promises of the fixed types `public.data` and `public.folder`; programs that only take URLs refuse them.
- The receiver gives the place, so nothing is copied twice. Requests come one per item; those within 200 ms become one job. Each is told when its own item is complete, and one that fails does not stop the others.
- An existing file is never replaced, and a failed or cancelled item leaves nothing behind.
