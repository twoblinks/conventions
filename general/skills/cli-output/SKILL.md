---
name: cli-output
description: Write or change what a command-line program prints for people - colours, NO_COLOR, alignment and tables, clickable links, progress bars and spinners, log colours. Libraries for Rust and Python. Interactive interfaces - skill `ui-design`.
---

# Output of command-line programs

## Colour: when, and when not

Every program that styles its output, including log lines:

1. `NO_COLOR` set and not empty (<https://no-color.org>): no escape codes
   at all, neither colour nor bold, underline or links.
2. Otherwise colour only when that stream (stdout, stderr) is a terminal;
   `TERM=dumb` is none. `CLICOLOR_FORCE` forces colour into a pipe,
   `CLICOLOR=0` switches it off.
3. A `--color auto|always|never` flag, where there is one, wins.
4. Output for machines (`--json`, files) is never styled.

Styling only adds: the words and line breaks are the same without it.

## Libraries

Recommendations, each with its reason. Deviate when a program has a good
reason, and then update this skill, so the next program follows the new
choice.

| Need | Rust | Why |
|---|---|---|
| Styles | `anstyle` | Comes with clap: no extra build; same styles for `--help` (`Command::styles`). |
| Writing | `anstream` (`println!`, `stdout()`) | Applies the rules above and strips codes (also links) in a pipe. |
| Tables | `comfy-table` (`default-features = false`; `custom_styling` for coloured cells) | Small, aligns to terminal width; already in use. A few columns inside a label/value report: pad by hand (below), since comfy-table cannot indent under a label and coloured cells add `console`. |
| Links | OSC 8 by hand (`\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\`), `supports-hyperlinks` to detect | One line of code; `anstream` strips it in a pipe. |
| Progress | `indicatif` (+ `tracing-indicatif` for logs) | The standard; its `console` follows `NO_COLOR` and works next to `anstream`. |
| Python | `rich` | Tables, progress and links in one; `NO_COLOR` needs one setting (below). |

Not chosen: `owo-colors` (a second colour system next to clap's),
`tabled` (more than we need), `colored` (global state), `termcolor`
(replaced by `anstream`), `nu-ansi-term` directly, escape codes by hand
other than OSC 8.

## Rust details

- One palette per repository as `anstyle::Style` constants: bold values,
  dimmed explanations, green good, yellow needs action, red errors.
- Align `label  value` lines by padding the plain label
  (`{label:<width$}`) before styling it: escape codes count in `format!`
  widths. Rows of several fields are a table (`comfy-table`, preset
  `NOTHING`); under a label, pad each cell's plain text to its column's
  widest and style it after.
- Fitting a table to the terminal: comfy-table needs its `tty` feature
  (crossterm) to know the width. Without it, read the width of a
  terminal stdout with `rustix::termios::tcgetwinsize` and decide
  yourself (e.g. print rows as `column: value` lines when the table is
  wider).
- Links: only where `supports_hyperlinks::on(...)` says so. Where people
  copy a URL, the visible text is the URL.
- `indicatif` draws on stderr, and nothing when it is not a terminal:
  print a summary line at the end. Other output while a bar shows goes
  through `ProgressBar::println` or `suspend`. `console` lets
  `CLICOLOR_FORCE` win over `NO_COLOR`. With a `--color` flag, set
  both `anstream::ColorChoice::write_global` and
  `console::set_colors_enabled[_stderr]`.
- Logs: `tracing_subscriber::fmt`'s default follows `NO_COLOR` but not
  the terminal; `.with_ansi(true)` overrides `NO_COLOR`. Keep the default
  and only add `.with_ansi(false)` when the stream is not a terminal.
- Tests compare the plain text (`anstream::adapter::strip_str`).

## Python details

`rich`: `Console(stderr=True)` for messages and status. Its own
`NO_COLOR` handling drops colours but keeps bold and links: pass
`color_system=None` when `NO_COLOR` is not empty. It forces colour with
`FORCE_COLOR`, not `CLICOLOR_FORCE`. Machine output with `print` or
`json.dump`, not through `Console`.
