# How the window talks to the engine

The page calls `window.__TAURI__.core.invoke(command, args)` and listens with `window.__TAURI__.event.listen`.
On the website, `ui/demo.js` provides the same two functions over a made-up laptop.

Rules that hold everywhere:

- **The window never sends a path to change something.** It sends item ids it was given. `open_path` takes text the
  person typed, and only ever lists a folder.
- Times are Unix seconds. Sizes are bytes. A failed command rejects with one plain sentence, ready to show.
- Field names are exactly as in `core/src/types.rs` (snake_case enums and fields). Argument names are camelCase.

## Reading

| Command | Arguments | Returns |
| --- | --- | --- |
| `home` | | `{ recent: Item[], folders: Item[], drives: Drive[] }` |
| `places` | | `{ places: Item[], pinned: Item[], drives: Drive[] }`; places are Desktop, Documents, Downloads, Pictures, Videos |
| `open` | `id` | `Listing` for a folder |
| `open_path` | `text` | `Listing` |
| `up` | `id` | `Listing` of the parent folder |
| `refresh` | `id` | `Listing` of the same folder, read again |
| `look_inside` | `id` | `{ item: Item, pictures: Item[] (up to 6), files, folders, size, biggest: Item or null }` |
| `details` | `id` | `{ item: Item, path, opened_by_you: time or null, open_in: string[] }` |
| `find` | `query: { text, kind, min_size, idle_days, limit }` | `{ total, items: Item[], took_ms }` |
| `index_progress` | | `{ ready, files }` |

`Listing` is `{ here: Item, trail: Item[], items: Item[], size: number or null, note: Note or null }`. `trail` runs from
the drive to `here`. `Note` is `{ level: "leave" | "care" | "clearable", text }`.

`Drive` is `{ item: Item, letter, label, total, free, parts: [{ kind, size }] }`. `parts` is empty until the index is ready.

Pictures come from `thumbUrl(id, size)`, defined in `ui/app.js`: `http://thumb.localhost/<id>?s=<size>` in the app. If
`window.__DEMO_THUMB__` exists it is called instead with `(id, size)` and returns a URL or null.

## Changing

| Command | Arguments | Returns |
| --- | --- | --- |
| `launch` | `id` | opens a file with its usual program |
| `reveal` | `id` | shows it in Windows' own explorer |
| `rename` | `id, name` | `Item` |
| `new_folder` | `id, name` (id of the folder it goes in) | `Item` |
| `check` | `ids` | `{ warning: string or null }`: ask before moving, renaming or deleting something risky |
| `clashes` | `ids, target` | `string[]`: names that already exist in the target folder |
| `start` | `action, ids, target, clash` | job id; `target` is a folder id, or null for `recycle` |
| `cancel` | `job` | |
| `retry` | `job` | job id: tries only the failed parts again |
| `jobs_now` | | `Job[]` |
| `changes` | | `Change[]`, newest first |
| `undo` | `change` | |
| `clip_copy` | `ids, cut` | puts files on the Windows clipboard |
| `clip_paste` | `target, clash` | job id; rejects if the clipboard holds no files |
| `set_colour` | `id, colour` | colour is `coral`, `green`, `sun`, `sky` or null |
| `pin` | `id, on` | |

## Events

| Event | Payload | When |
| --- | --- | --- |
| `job` | `Job` | several times a second while running, and once at the end |
| `changed` | `{ folder: id }` | something inside a folder that is on screen changed on disk |
| `index` | `{ ready, files }` | while the index builds, and once when it is ready |
