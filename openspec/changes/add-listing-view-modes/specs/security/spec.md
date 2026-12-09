## ADDED Requirements

### Requirement: File property extraction is bounded and inert
Reading properties for Details columns (EXIF, image dimensions, audio tags and duration, PDF info, folder item counts) SHALL treat every file as hostile input. Each extraction SHALL be bounded: EXIF and image headers SHALL read at most 512 KiB from the start of the file and decode no pixels; the audio probe SHALL read only container headers and tags (tag data capped at 64 KiB, cover art skipped), SHALL decode no audio and SHALL never start an external program; PDF info SHALL be read only from files of at most 32 MiB. Reads SHALL run on a dedicated pool of two workers with a queue of at most 256 requests, and requests for folders no pane shows any more SHALL be dropped before they run; folder item counts SHALL stop at 100 000 entries and show `100 000+`. Parsers SHALL NOT panic on malformed input; a parse failure leaves the cell empty. Every extracted string SHALL be capped (256 characters), stripped of control and bidirectional-override characters before display, and SHALL never be interpreted (no markup, links or paths are followed). Extraction SHALL only read files the user can already list, SHALL not follow symlinks out of the folder for content reads beyond what opening the file does, and SHALL never write anything (no cache files beside the user's files). Owner/group name lookups SHALL use bounded, cached system calls and SHALL never spawn a program.

#### Scenario: Malformed EXIF
- **WHEN** a JPEG's EXIF block declares an IFD offset beyond the file and a 4 GiB tag count
- **THEN** extraction stops within its byte and time budget, the cells stay empty, and the app keeps running

#### Scenario: A hostile camera model string
- **WHEN** a photo's Model tag holds 10 000 characters including a right-to-left override and newlines
- **THEN** the cell shows at most 256 characters without the control or override characters

#### Scenario: Hostile EXIF and image headers
- **WHEN** a folder holds files whose EXIF loops back on itself, nests 4 000 pointers, overflows count × size, or whose PNG/GIF/TIFF/HEIF headers claim gigapixel sizes or 4 GiB boxes
- **THEN** every reader returns within its budget without panicking, unreadable values stay empty, and no pixels are decoded

#### Scenario: A huge folder for Items
- **WHEN** the Items column is shown for a folder containing 2 million entries
- **THEN** counting stops at 100 000 and the cell reads `100 000+`
