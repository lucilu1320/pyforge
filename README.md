<p align="center">
  <img src="assets/icon-256.png" width="128" height="128" alt="Stoke icon">
</p>

<h1 align="center">Stoke</h1>

<p align="center">
  A small IDE for Python and six other languages, with a Liquid Glass
  interface, written in Rust.
</p>

<p align="center">
  <a href="https://github.com/lucilu1320/stoke/actions/workflows/ci.yml"><img src="https://github.com/lucilu1320/stoke/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
</p>

Stoke has an editor, a file tree, a Run button and an output pane, in one
window and one binary. The interface follows Apple's Liquid Glass guidance: the
toolbar, sidebar and sheets are drawn as refracting glass above the code, and
the code itself stays plain.

Stoke was called PyForge until December 2026. The first time it starts, it
takes the settings of a PyForge on the same machine along with it.

![Stoke in dark appearance](docs/dark.png)

![Stoke in light appearance](docs/light.png)

The same source builds on macOS, Windows and Linux. [Status](#status) says what
has been tested where.

## Install

There are no prebuilt downloads yet, so you build it from source. That is three
steps.

### 1. Install the tools

| You need | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Rust 1.95 or newer | [rustup.rs](https://rustup.rs) | [rustup.rs](https://rustup.rs) | [rustup.rs](https://rustup.rs) |
| A C linker | `xcode-select --install` | "Desktop development with C++" from Visual Studio Build Tools, which the Rust installer offers to set up | `sudo apt install build-essential`, or your distribution's equivalent |
| Python 3 | python.org, Homebrew or pyenv | python.org or the Microsoft Store | usually already installed |

If you already have Rust, run `rustc --version`. If it prints a version older
than 1.95, run `rustup update stable`.

### 2. Get the code

```sh
git clone https://github.com/lucilu1320/stoke.git
cd stoke
```

### 3. Build and run

```sh
cargo run --release
```

The first build compiles the UI toolkit and takes a few minutes. After that a
rebuild takes seconds. The binary is `target/release/stoke`
(`stoke.exe` on Windows). It needs no other files, so you can copy it anywhere.

To install it as a command you can run from any folder:

```sh
cargo install --path .
stoke                  # start empty
stoke script.py        # open a file
stoke path/to/project  # open a folder
```

### macOS: build an app you can double-click

```sh
./scripts/bundle-macos.sh --install
```

This builds `Stoke.app` with its icon and copies it to `/Applications`. Leave
out `--install` to get it in `target/Stoke.app` instead.

`Stoke.app` then appears under **Open With** for Python, Markdown and text
files in the Finder, and opens a single file without needing a folder. To make
it the app that opens `.py` files on a double-click, choose **Get Info** on any
`.py` file, pick Stoke under **Open with**, and click **Change All**.

A file opened this way while Stoke is closed is shown on its own, with the
sidebar hidden, unless it belongs to the folder you had open last. Your project
is left as it was, and comes back the next time you start Stoke by itself.

The app is signed ad hoc, which is enough for the Mac that built it. It is not
notarised, so a copy sent to another Mac will be blocked by Gatekeeper. Build it
on each Mac instead.

An app started from the Finder does not see the `PATH` from your shell. If
Stoke picks a different Python than your terminal does, choose the one you
want once and it is remembered. See
[Choosing the Python interpreter](#choosing-the-python-interpreter).

### Updating

```sh
git pull
cargo run --release
```

## Use

1. Open a folder. Pass it on the command line, choose **Open Folder…** from the
   **⋯** menu, or drop the folder on the window.
2. Open a file from the sidebar, or press **+** to make a new one.
3. Press **Run** (`F5` or `Ctrl+R`). Stoke saves the file and runs it.
4. If the program calls `input()`, type in the field under the output and press
   Return.
5. If the program fails, click a `File "…", line N` line in the traceback to
   jump to that line.

### What is in it

The editor numbers the lines, highlights the current line and the matching
bracket, and draws indent guides. It has undo and redo, tabs, and find and
replace.

Stoke is built for Python and also works in six other languages:

| Language | Coloured | Run does this |
| --- | --- | --- |
| Python | yes | `python -u file.py` |
| Java | yes | `java File.java`, which needs JDK 11 or newer |
| C | yes | compiles with `cc`, then runs the program |
| C++ | yes | compiles with `c++ -std=c++17`, then runs the program |
| Rust | yes | `cargo run` for a file in a Cargo project's `src`, otherwise `rustc` and then the program |
| Ruby | yes | `ruby file.rb` |
| Shell | yes | `bash file.sh`, or `zsh` for a `.zsh` file |
| JSON | yes | not run |

Many other kinds of file are coloured as well, YAML, JavaScript and Makefiles
among them, without being run. So are the small settings files a project
keeps beside its code: `.env`, `.gitignore` and `.gitattributes`,
`pyproject.toml` and other TOML, `.ini` and `.cfg` files, `requirements.txt`
and a `Dockerfile`. The status pill at the bottom right names the language of
the file in front.

Stoke runs a file with the tools already on your machine and installs none
itself. When one is missing, the output pane says which, and how to get it on
your system:

| Language | Needs | Usual way to get it |
| --- | --- | --- |
| Python | Python 3 | [python.org/downloads](https://www.python.org/downloads/) |
| Java | a JDK, version 11 or newer | [adoptium.net](https://adoptium.net). Ubuntu or Debian: `sudo apt install default-jdk` |
| C, C++ | `cc` and `c++`, or `clang`, or `gcc` | macOS: `xcode-select --install`. Ubuntu or Debian: `sudo apt install build-essential`. Windows: [MSYS2](https://www.msys2.org) |
| Rust | `rustc`, and `cargo` for a project | [rustup.rs](https://rustup.rs) |
| Ruby | `ruby` | On the Mac this was written on, macOS includes it. Ubuntu or Debian: `sudo apt install ruby`. Windows: [rubyinstaller.org](https://rubyinstaller.org) |
| Shell | `bash`, or `zsh` for a `.zsh` file | macOS and Linux include them. Windows: [Git for Windows](https://gitforwindows.org) |

Typing follows the language. In Python a new line keeps its indent, gains a
level after `:` and loses one after `return`, `pass`, `break`, `continue` or
`raise`. In the others a new line keeps its indent. Toggle Comment uses the
language's own marker, `#` or `//`. In every language brackets and quotes close
themselves, typing the closing character steps over it, and pressing Return
between a pair of brackets opens a block. Typing a bracket or quote with text
selected wraps the selection. Tab and Shift+Tab indent and dedent a block, and
Backspace in leading whitespace removes a whole indent level. The indent is
four spaces in every language.

Output appears as it is printed. A program compiled for a run is built into
Stoke's own cache folder and deleted when the run ends. The output
pane colours each line by what it is. A compiler's error is red on a red wash
and clicking it jumps to the line it names. In a traceback, the `File` lines are blue
and can be clicked, the quoted source is plain, and the line naming the error is
red on a red wash. Warnings are yellow, debug-level log lines are dimmed, and the
header says in green or red how the run ended.

The sidebar draws the folder tree with branch lines, and lights the branch of
the folder you are working in. Every entry has an icon in the colour of its
kind: folders blue, Python yellow, prose teal, settings purple, other code
orange. Tabs carry the same icon. Names starting with a dot sort last and are
dimmed. The sidebar creates, renames and deletes files from its right-click
menu. Open files that are not in the folder are listed above it, under
**Other Open Files**, each with the name of the folder it lives in, so the
sidebar never shows a file under a folder it does not belong to.
A CSV or TSV file opens as a table: a heading row, numbered rows with a
light stripe, and numbers set to the right in their own colour. Columns can be
dragged wider. **Edit** in the toolbar shows the same file as text, which is
where it is changed, and **Table** goes back. Double-clicking a row opens the
text at that row. The separator is a comma, semicolon, tab or bar, whichever
the first row uses most.

An Excel workbook (`.xlsx`, `.xlsm`) opens to be looked at: a tab for each
sheet, columns headed A, B, C and rows numbered as the spreadsheet numbers
them. Hidden sheets are shown and marked. Stoke does not change workbooks:
**Open in App** in the toolbar hands the file to your spreadsheet program. Up
to 200,000 rows and 200 columns of a sheet are shown, and the sheet says so
when part of it is left out.

A Word document (`.docx`) opens in the reading view, with its headings, bold
and italic, lists and tables. Stoke shows it and does not change it: **Open in
App** hands it to your word processor. Pictures, footnotes, headers and
footers are not shown, and a numbered list is shown with bullets. About the
first million characters of a document are shown, which is several hundred
pages, and the document says so when it is cut short.

Presentations, PDFs, and the older kinds of Word document and spreadsheet
(`.doc`, `.xls`) are not shown in Stoke. Opening one gives a tab that says so, with **Open in
App**, which hands the file to the program your system uses for it, and on
macOS **Quick Look**, which previews it without opening that program.

**Go to File** (`Ctrl+P`) opens a file by typing part of its name. The command
palette (`Ctrl+Shift+P`) lists every action.

Markdown and text files open in a reading view. Markdown is drawn as a
formatted page, with headings, lists, tables, links and code blocks, and Python
blocks take the editor's colours. Plain text is shown wrapped to a readable
width. The toolbar's **Edit** button, where **Run** sits for code, switches to
the editor, and **Read** switches back. A link to a web page opens in your
browser, a link to a file beside the document opens it in Stoke, and any other
kind of link is ignored. A document can show PNG or TIFF pictures of up to
16 MB that sit in its own folder or below it. Pictures from the web, or from
elsewhere on disk, are not loaded.

Stoke reopens the last folder and files when it starts.

## Keys

`Ctrl` is `⌘` on macOS. On a Mac keyboard `F5` needs the `fn` key, so `⌘R` is
easier there.

| Action | Keys |
| --- | --- |
| Run | `F5` or `Ctrl+R` |
| Stop | `Shift+F5` or `Ctrl+.` |
| New file, open file, open folder | `Ctrl+N`, `Ctrl+O`, `Ctrl+Shift+O` |
| Save, save as | `Ctrl+S`, `Ctrl+Shift+S` |
| Close tab | `Ctrl+W` |
| Next and previous tab | `Ctrl+Tab`, `Ctrl+Shift+Tab` (the Control key on every system) |
| Jump to tab 1 to 9 | `Ctrl+1` to `Ctrl+9` |
| Command palette | `Ctrl+Shift+P` |
| Go to file | `Ctrl+P` |
| Go to line | `Ctrl+L` |
| Find, find and replace | `Ctrl+F`, `Ctrl+Alt+F` |
| Next and previous match | `Ctrl+G`, `Ctrl+Shift+G`, or Return and Shift+Return in the find field |
| Toggle comment | `Ctrl+/` |
| Reading view, for Markdown and text | `Ctrl+Shift+V` |
| Duplicate line | `Ctrl+D` |
| Move line up or down | `Alt+↑`, `Alt+↓` |
| Show or hide the sidebar, the output | `Ctrl+B`, `Ctrl+J` |
| Larger, smaller, default text | `Ctrl++`, `Ctrl+-`, `Ctrl+0` |

Clicking a line number selects that line.

## Choosing the Python interpreter

Stoke looks for an interpreter in this order and uses the first one it finds:

1. The one you picked, if you picked one.
2. A virtual environment in the open folder named `.venv`, `venv` or `env`,
   once you have agreed to use it.
3. `python3`, `python` or `py` on your `PATH`.
4. `/opt/homebrew/bin/python3`, `/usr/local/bin/python3`, `/usr/bin/python3`.

A folder's own environment is a program that came with the folder, so Stoke
asks before using it and does not run it until you agree. If you agree, it
remembers that for the folder. If you decline, it uses the next interpreter in
the list and asks again the next time it starts.

Stoke remembers the folder by where it is, not by what is in it. To take
your agreement back, delete the folder's `trusted=` line from the
[settings file](#settings).

The interpreter's version shows at the bottom right of the window. Click it, or
choose **Python Interpreter…** from the **⋯** menu, to pick a different one.

A script runs with its own folder as the working directory. **Run Arguments…**
in the **⋯** menu sets arguments passed on every run. They are split on spaces,
and quoting is not supported.

## Settings

Appearance, text size, the last folder and the open files are saved in one
plain text file:

| System | File |
| --- | --- |
| macOS | `~/Library/Application Support/stoke/session.conf` |
| Windows | `%APPDATA%\stoke\session.conf` |
| Linux | `$XDG_CONFIG_HOME/stoke/session.conf`, or `~/.config/stoke/session.conf` |

Delete the file to reset everything. A `pyforge` folder beside it is left over
from before the app was renamed, and can be deleted once Stoke has started.

The **⋯** menu also has **Reduce Transparency**, which swaps the glass for
opaque surfaces, and **Reduce Motion**, which turns off the animations.

## Troubleshooting

| What you see | What to do |
| --- | --- |
| `error: package requires rustc 1.95 or newer` | Run `rustup update stable` and build again. |
| "No Python" at the bottom right | No interpreter was found. Click the label and pick the `python3` or `python.exe` you want. |
| The toolbar and sidebar look flat, not glassy | Either Reduce Transparency is on, or the graphics driver could not run the glass shaders. In the second case Stoke prints one line starting with `stoke: glass renderer` to the terminal and carries on with opaque surfaces. Everything else works the same. |
| A file will not open | Stoke opens UTF-8 text files up to 8 MB. |
| macOS says `Stoke.app` is damaged or cannot be opened | The app was copied from another Mac. Build it on this one with `./scripts/bundle-macos.sh`. |

## Status

This is version 0.1.0. It is built with Rust 1.100 and egui 0.38, the current
releases at the time of writing.

Every push is built, linted and unit-tested on Linux, macOS and Windows by
[GitHub Actions](.github/workflows/ci.yml). The macOS job also builds
`Stoke.app`.

Each feature in this README was exercised by hand on Linux, driving the release
build through a virtual display. That run used a software renderer, so it shows
the glass is drawn correctly and says nothing about frame rate on a real GPU.

On macOS it has been built and started on an Apple Silicon Mac, where the glass
shaders compiled without error. On Windows it has only been built and
unit-tested, not used.

Running Java, C, C++, Rust, Ruby and shell files has been checked on macOS
only, by a test that builds and runs a real program in each. On Linux it should
behave the same. On Windows the C and C++ compilers Stoke looks for (`cc`,
`clang`, `gcc`) are usually not installed, and shell scripts need `bash`.
Stop ends a program together with everything it started. On Windows that part
is written but has never been tried on a real machine.

Not yet exercised by hand: drag and drop, middle-click to close a tab, and
dragging the edge of the sidebar or output to resize them.

Limits worth knowing before you rely on it:

- Languages other than Python are coloured by a grammar, which is slower than
  Stoke's own Python tokenizer. Typing stays quick. A long file is coloured
  a slice at a time, so its colours fill in from the top over a moment after
  it opens, and the window does not wait for them. A line over 1,000
  characters, and any file over 4 MB, is shown without colours.
- Cost grows with file length. On a slow test machine a 6,300-line file costs
  about 4 ms per frame and 12 ms per keystroke. Ordinary files are far below
  that.
- Text inside a selection is drawn in the plain text colour, not its syntax
  colours.
- There is no autocomplete, linting or debugger, no multiple cursors, no word
  wrap, and one window. That is the intended scope.

## How it works

[docs/DESIGN.md](docs/DESIGN.md) explains which Apple guidelines were applied
and how, how the glass is rendered, and how the editor and the text pipeline
are put together.

## Contributing

Bug reports and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md)
has the steps.

## License

MIT. See [LICENSE](LICENSE).

Stoke is an independent project. It is not affiliated with or endorsed by
Apple. "Liquid Glass" is the name of Apple's design language; the glass effect
here is a separate implementation written for this project. The syntax colours
follow the default Xcode themes. The UI toolkit is
[egui](https://github.com/emilk/egui).
