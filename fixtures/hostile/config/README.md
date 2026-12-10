# Hostile config files

Inputs for `crates/sat-core/tests/hostile.rs`. Each file must parse without
a panic and within a time bound. Every `*.conf` here is parsed by the test.

The test also generates the files that are too large to keep in git: a
10 MB line, a 10 MB file of many short lines, 100,000 lines of unknown
keys, 100,000 valid palette lines, and a line of 1 MB of `=`.

| File | Case |
|------|------|
| `binary-garbage.conf` | 3000 random bytes |
| `invalid-utf8.conf` | invalid UTF-8 in keys and values |
| `nul-bytes.conf` | NUL bytes in keys, values and alone |
| `huge-numbers.conf` | numbers that overflow `f32` and `usize` |
| `nan-inf-font-size.conf` | `NaN`, `inf`, `infinity` as font size |
| `palette-index-999.conf` | palette indexes out of range |
| `empty-values.conf` | empty values, empty quoted key |
| `equals-only.conf`, `equals-lines.conf` | lines made of `=` |
| `cr-mess.conf` | lone and doubled CR |
| `bom-quotes.conf` | two byte order marks, unclosed quotes |
| `link-command.conf` | unclosed quotes, trailing backslash, `%s` in the program, too many `%s`, empty words |
