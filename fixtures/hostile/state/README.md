# Hostile state files

Inputs for the state part of `crates/sat-core/tests/hostile.rs`. The test
copies each `*.json` to a private directory (a rejected file is renamed to
`state.json.bad`), loads it within a time bound, and checks the result: a
usable file loads (entries repaired or dropped), any other file starts
fresh with one project "New Project" and a kept `.bad` copy. The test has a
table with the expected result for each file; a new file needs an entry.

The test also generates the inputs that are too large to keep in git: a
2 MiB file, a file with 100,000 nested arrays, 1500 projects, a 900 KB
project name, a name of a million control characters, a 900 KB command.

| File | Case | Result |
|------|------|--------|
| `empty.json` | 0 bytes | rejected |
| `garbage.json` | binary bytes | rejected |
| `truncated.json` | cut inside the second project | rejected |
| `wrong-type-projects.json` | `projects` is an object | rejected |
| `wrong-type-fields.json` | string ID, number name, null directory | rejected |
| `wrong-type-version.json` | version is a string | rejected |
| `negative-id.json` | ID -1 | rejected |
| `id-over-u64.json` | ID 2^64 | rejected |
| `id-1e400.json` | ID `1e400` | rejected |
| `id-fraction.json` | ID 1.5 | rejected |
| `version-huge.json` | version 2^64-1 | rejected |
| `version-2.json` | other version | rejected |
| `no-version.json` | no version | rejected |
| `deep-nesting.json` | arrays nested past the parser's limit | rejected |
| `invalid-utf8.json` | invalid UTF-8 in a name | rejected |
| `lone-surrogate.json` | `\ud800` escape in a name | rejected |
| `missing-dir.json` | a project without `dir` | rejected |
| `bom.json` | byte order mark before the JSON | rejected |
| `trailing-data.json` | two documents | rejected |
| `control-bidi-names.json` | NUL, ESC, bidi and zero-width characters in names; empty name after cleaning; NUL in a directory | loaded, repaired |
| `duplicate-ids.json` | the same ID three times | loaded, duplicates dropped |
| `max-id.json` | ID 2^64-1 | loaded |
| `unknown-fields.json` | unknown fields at both levels | loaded |
| `wrong-type-command.json` | `command` is an array | rejected |
| `bad-commands.json` | line break, ESC, NUL and bidi control in commands; spaces around one | loaded, the four unusable commands cleared |
