## Decisions

1. **Free name first.** `Vfs::open_write` has no "create new" option, so the name is looked up with `stat` before writing. This costs one extra round trip per file on remote backends. Names in use are also reserved within the process, so two running copies cannot share one. Another program creating the same name between the lookup and the open is not covered.
2. **Long names** (over 100 bytes) are shortened so that the partial name is never longer than the final name.
3. **Sync scans** ask `fm_ops::is_partial` for exact locations, because `*.part` can be the user's own files. A `.part` file left by a crash is therefore an ordinary file to a sync; `.fmpart-*` files of earlier versions are still skipped.
4. **Unchanged:** the set-aside original during a replace (`.fmbak-*`), the editor's save file (`.fmsave-*`), split archive parts, and the phone backend's own temporary name for replacing a file directly.
