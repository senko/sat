# Hostile PTY streams

Small handcrafted byte streams. `crates/sat-term/tests/activity.rs` also
feeds the files (to an `Activity`, after a `Screen`), and
`crates/sat/tests/activity.rs` `cat`s some of them in a hidden shell.
`crates/sat-term/tests/terminal.rs` feeds each `*.bin` file to a fresh
`Screen` (whole, and in chunks of 4093 and 7 bytes) and checks: no panic;
frames can be read after each chunk; `plain_text` works; events and replies
drain; a resize afterwards works; clicks (up to a triple click), a drag and
`selected_text` work on what the stream left, also after more output; the
stream encodes as a paste; mouse events at many positions (inside, outside,
negative, not finite) encode without a panic, and `disable_mouse_reporting`
ends mouse tracking. The `kitty-*` files are made by
`node tools/make-image-fixtures.mjs` (deterministic;
`kitty-graphics-garbage.bin` is by hand); the tests also read the image
list and the pixels of every listed image and check the cap (ADR 0021).
Large streams (1 MiB unterminated OSC, DCS, APC and so on) are generated
by the test, not stored. Add a file for each new input
path.

| File | Content |
|------|---------|
| `truncated-csi`, `truncated-osc`, `truncated-dcs`, `truncated-utf8` | Sequences cut off at the end |
| `huge-csi-params`, `many-csi-params` | Numeric parameters beyond u32, 10,000 parameters |
| `invalid-utf8` | Stray continuation bytes, overlong forms, surrogates, 5-byte forms |
| `nul-flood`, `control-flood`, `esc-flood`, `bell-flood` | Floods of C0 characters |
| `kitty-graphics-garbage` | APC `G` with bad keys, bad base64, huge sizes, file transmission |
| `kitty-png-bomb` | A PNG that claims 10000x10000 with 100 MB of valid zeros (400 MB as RGBA); sat refuses it from the header |
| `kitty-png-header-bomb`, `kitty-dimensions` | PNG headers with 10000x10000, 10001, 20000, 65535, 2^31-1, 0 pixels and a few bytes of data; the same sizes as raw `s`/`v` |
| `kitty-png-invalid` | Bad CRC, garbage zlib, no IDAT, no IHDR, bad signature, palette and 16-bit PNGs with bad data, cut and empty PNGs, `o=z` with garbage, wrong length, right length, zlib around a PNG |
| `kitty-zlib-bomb` | `o=z` data that inflates to 100 MB for a 2x2 and a 5000x5000 image |
| `kitty-chunks-unfinished` | 300 chunk sequences that never end, interleaved with text, queries and stray chunks |
| `kitty-image-flood` | 6000 images with IDs and with numbers (`I=`), placed and not placed |
| `kitty-placement-flood` | 6000 placements of one image (sizes, offsets, z, cursor jumps), huge sizes, relative placements with huge offsets and cycles |
| `kitty-delete-flood` | 4000 transmissions, each followed by a delete with another target (all of `a`, `i`, `n`, `c`, `p`, `q`, `x`, `y`, `z`, `r`, `f` in both cases and bad ones) |
| `kitty-placeholder-garbage` | Virtual placements and 3000 groups of U+10EEEE cells with valid, repeated, missing and invalid marks, wide neighbors, all color forms, image IDs above 24 bits |
| `kitty-animation-flood` | 3000 frames (`a=f`) with all keys, bad frame numbers (0, 99, 2^31, 2^32-1), `a=a` and `a=c` with bad values, 500 delete and re-create cycles |
| `kitty-media-requests` | File, temporary file and shared memory requests (`t=f/t/s`) that name `/dev/zero`, `/dev/stdin`, `/proc/self/mem`, a missing path, the magic temporary names, `..`, an empty name, a NUL, with huge sizes |
| `osc52-garbage` | OSC 52 with bad base64, empty parts, read query, long payload |
| `title-invalid-utf8`, `notification-invalid-utf8`, `osc7-garbage` | OSC 0/2, 9, 777, 9;4, 7 with bad text |
| `queries-and-modes` | DSR, DA, XTVERSION, XTWINOPS, DECRQM, private modes, RIS |
| `osc7501-garbage` | Program status (OSC 7501): bad fields, states, ids, base64, control characters, oversized text, bad terminators, unterminated |
| `osc7501-ids` | 1000 distinct ids, nested ids, clear storms, a full reset (record limit) |
| `osc9-4-garbage` | OSC 9;4 with missing, negative, huge and extra fields, 2000 changing reports |
| `mouse-modes` | Mouse modes 9, 1000, 1002, 1003 and formats 1005, 1006, 1015, 1016: a flood of 3000 toggles, contradictory and combined sequences, all pairs, bad parameters, save and restore, mouse reports as output, partial sequences between toggles, a full reset. Ends with tracking on |
| `combining-flood`, `sixel-garbage`, `apc-pm-sos-garbage` | Grapheme clusters, sixel, APC/PM/SOS strings |
| `osc8-garbage` | OSC 8 hyperlinks: a URI over 2048 bytes and one near the limit, invalid UTF-8, C1 controls, DEL, a space and unsafe schemes in URIs, an empty URI with an id, an empty id, many parameters, ST terminators, 10,000 different links, a link across wrapped wide characters, a 100,000-character line of URL characters from `https://`, a link that is never closed followed by 6,000 lines. `terminal.rs` also hit-tests every cell for links (`hostile_files_leave_valid_links`) |
