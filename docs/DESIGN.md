<p align="center">
  <img src="../assets/icon-256.png" width="64" height="64" alt="Stoke icon">
</p>

<h1 align="center">Design notes</h1>

How Stoke is put together, and why. Read this before changing anything in
`src/glass.rs`, `src/widgets.rs` or `src/editor.rs`.

## Two layers

Apple's guidance separates an app into a content layer and a layer of controls
that floats above it. Stoke follows that split exactly.

The content layer is the editor and the output pane. Both are opaque and plain:
a background colour, text, and nothing else.

The control layer is the toolbar, the sidebar, the find bar, menus, sheets and
the status pill. All of it is glass.

`src/app/view.rs` paints in that order: content first, then the scroll edge
effect, then the glass. The order matters, because each glass shape samples
whatever was painted before it.

## Guidelines applied

The rules come from three Apple sources: the Human Interface Guidelines page on
[materials](https://developer.apple.com/design/human-interface-guidelines/materials),
the developer note
[Adopting Liquid Glass](https://developer.apple.com/documentation/technologyoverviews/adopting-liquid-glass),
and the WWDC25 session
[Get to know the new design system](https://developer.apple.com/videos/play/wwdc2025/356/).

| Guideline | In Stoke |
| --- | --- |
| Keep glass out of the content layer. | The editor and output use flat colours. Only controls are glass. |
| Let content scroll beneath controls, and use a scroll edge effect instead of a divider. | The editor runs to the top of the window. Code blurs and fades as it passes under the toolbar. No separator line sits between a bar and the content. |
| Group toolbar items by function. Do not mix text and icons in one group. Tint the primary action and keep it apart. | Find and Commands share a capsule. More has its own. Tabs share one. Run is a separate tinted capsule that turns into Stop. |
| Make nested shapes concentric: inner radius is outer radius minus padding. | A 16 pt sidebar with 8 pt padding holds 8 pt rows. A 14 pt popover with 6 pt padding holds 8 pt rows. A 36 pt capsule holds 28 pt buttons. |
| Sidebars float as an inset pane. | The sidebar is inset 8 pt from the window edges and casts its own shadow. |
| A task that interrupts gets glass plus a dimming layer. Menus open from their source. | Sheets dim the window. Popovers open from the button or the pointer. |
| Use title-style capitalisation. | "Open Folder…", "Go to Line", "Output". |
| Respect Reduce Transparency and Reduce Motion. | Both are in the More menu. The first swaps glass for opaque surfaces of the same shape. The second makes animations settle at once. |
| Return never triggers a destructive action. | In an alert, Return picks the prominent button if there is one and otherwise cancels. Delete always needs a click. |

The syntax colours are the default Xcode light and dark themes. The icon follows
the same guidance for icons: one idea, built from a few filled, semi-transparent
shapes, centred on the icon grid. `scripts/icon.py` draws it.

## The glass renderer

egui, the UI toolkit, has no backdrop filter, so `src/glass.rs` supplies one. A
glass shape is an egui paint callback. When egui reaches it in the draw list,
the callback does three things with raw OpenGL:

1. Copies the pixels already on screen under the shape into a texture.
2. Downsamples that texture by 4 (by 8 on high-density displays) and runs two
   or three passes of a separable 9-tap Gaussian blur over it.
3. Draws the result back through a fragment shader.

The shader works from a signed distance field of a rounded rectangle, which
gives it the shape, an antialiased edge and a surface normal in one function.
With those it does the following.

- Refraction: near the edge, the lookup into the blurred backdrop is pushed
  outward along the normal, so the rim bends in what lies just beyond it. Red
  and blue are sampled at slightly different offsets for a trace of dispersion.
- Tint: saturation is raised, then the colour is mixed toward the material's
  tint.
- Rim light: a thin highlight follows the edge, brightest where the normal
  faces the upper left, with a fainter return on the opposite side.
- Shadow: a soft drop shadow is drawn outside the shape only.
- Energy: the surface brightens slightly around the pointer while it hovers.

There are four materials, defined in `src/widgets.rs`:

| Material | Used for | Character |
| --- | --- | --- |
| Regular | Sidebar, find bar, menus, toasts | Text-heavy surfaces, more tint |
| Control | Toolbar capsules, status pill, plain buttons | Thinner, shows more of the code |
| Sheet | Modal sheets | Thickest, with a wider blur and a stronger shadow |
| Tinted | Run and other primary buttons | Mostly the accent colour |

The scroll edge effect under the toolbar uses the same blur with a vertical
fade instead of a shape.

If the shaders fail to compile, or a GL error appears later, the renderer turns
itself off and prints one line to stderr. Every caller then draws an opaque
rounded rectangle of the same size, which is also what Reduce Transparency
does. Nothing else depends on the glass.

This is an approximation of Apple's material. It has no environment lighting,
and the lens is a simple edge model.

## Motion

`src/motion.rs` animates with damped springs instead of fixed-length easing
curves. A spring keeps its velocity when its target changes, so reversing an
animation halfway through looks continuous. Two presets cover everything:
`SNAPPY` for opacity and hover, which never overshoots, and `FLUID` for layout,
which overshoots slightly.

Scrolling uses egui's kinetic scrolling with rubber-banding at the edges.

Reduce Motion makes every spring jump straight to its target.

## The editor

The editor is egui's `TextEdit` with additions. `TextEdit` supplies the caret,
selection, clipboard, input methods and undo. `src/editor.rs` adds the rest.

Code-aware keys (Return, Tab, brackets, quotes, comment toggle and so on) are
taken out of the input queue before `TextEdit` sees them and applied by the pure
functions in `src/text_ops.rs`. Several keystrokes can arrive in one frame, so
the interception keeps their order: if a key that belongs to `TextEdit` comes
first, later intercepted keys wait one frame. Without that, typing `range(`
quickly could come out as `rang(e`.

The editor is one scroll area that scrolls both ways. The line-number gutter is
not a separate pane. It is painted over the text at the left edge of the
viewport, so it stays put while long lines slide under it.

Current-line highlight, bracket matching, indent guides, search marks and line
numbers are drawn only for the rows on screen.

## Text pipeline

`src/lexer.rs` is a hand-written Python tokenizer made for colouring. It always
makes progress and never fails, because the text is usually half-typed. Its
spans cover the source with no gaps or overlaps, and a unit test checks that on
awkward inputs.

`src/highlight.rs` turns the spans into an egui layout job. The lexer runs once
per edit, keyed on a hash of the text. Neighbouring spans of the same colour are
merged, and whitespace is folded into the span before it, which roughly halves
the job.

Every other language is coloured by `src/grammar.rs`, from the grammars
Sublime Text uses, through the `syntect` crate. A grammar names each token with
a dotted scope such as `string.quoted.double.java`, and the scopes follow a
shared convention, so one table maps them all onto the token kinds the Python
tokenizer produces. Every language is therefore drawn in the same colours.

A grammar is hundreds of times slower than the tokenizer, so a file is never
coloured whole on a keystroke. For each line the module keeps what it produced
and the state the grammar was left in. After an edit it keeps the unchanged
lines at the start, recolours from the first changed line, and stops as soon as
the state at the end of a line matches what it was before, since nothing below
can then differ. On a 6,000-line file a keystroke recolours one line in under a
millisecond; the first colouring takes 0.1 to 0.8 seconds in all. Measure with:

```sh
cargo test --release grammar::perf -- --ignored --nocapture
```

Colouring runs on the thread that draws the window, and a file can be written
to make a grammar crawl: on some input its cost grows with the square of the
line's length. So no call colours for longer than 12 ms (`BUDGET`). The lines
it did not reach are drawn plain, and the next frame carries on from there, so
a long file's colours fill in from the top while the window stays usable. A
line over 1,000 characters is not parsed at all. A 4 MB file made to be as
slow as possible is coloured in about 50 seconds, and no call along the way
took more than 60 ms; before the limit, opening it froze the window for
minutes. Code blocks in the reading view share 24 ms a frame in the same way.

`src/conf.rs` colours the small settings files a project keeps beside its
code: `.env`, `.gitignore`, TOML, INI, `requirements.txt`, a `Dockerfile`. The
bundled grammars know none of them. They are all read a line at a time, so
this is a short tokenizer written by hand, as the Python one is, and like it
its spans cover the text with no gaps whatever the text holds. A file's name
picks the flavour.

`src/lang.rs` decides which language a file is in, from its name or its `#!`
line, and with that how typing behaves and how it is run.

The laid-out text itself is cached by egui, one paragraph at a time, so a
keystroke re-shapes only the line that changed.

Measured on a 6,300-line, 190 KB file, on a slow two-core test machine: lexing
takes about 2 ms, opening about 0.1 s, an idle frame about 4 ms and a keystroke
about 12 ms. Reproduce with:

```sh
cargo test --release perf -- --ignored --nocapture
```

## Repainting

The app repaints on input, while a spring is moving, and while a program is
running. Otherwise it draws nothing. A focused editor with a blinking caret
repaints only at each blink.

Work that can block stays off the UI thread: reading a program's output,
waiting for it to exit, and probing for a Python interpreter.

## Files opened from the Finder

On macOS, a file opened with **Open With** or dropped on the Dock icon arrives
as a message to the application, not as a command-line argument. When it
launches Stoke, it arrives during start-up, before the window exists.

eframe would normally make and run the event loop itself. Stoke makes it in
`src/main.rs` instead, so that it can start listening first. winit, eframe's
windowing layer, sets its own application delegate and stops the app if that
delegate is replaced, and the delegate has no method for opening files. So
`src/open_files.rs` adds that one method, `application:openURLs:`, to winit's
delegate class. The paths wait in a queue until the app takes them, and are
then opened like files dropped on the window.

A launch to open files is a *visit* when none of them is a folder and none
belongs to the folder that was open last time (`starts_as_a_visit` in
`src/app.rs`). Someone who double-clicks a note in the Finder wants that note,
not last week's project around it. So a visit shows those files alone, with the
sidebar hidden, and neither restores the saved folder and tabs nor saves over
them: starting Stoke by itself afterwards brings the project back as it was.
Opening a folder ends a visit. So does **Reopen** in the sidebar, which brings
back the saved folder and its tabs behind the file in front. A file from inside
the last folder is not a visit: the project is restored and the file opens in
it. A file opened while Stoke is already running becomes one more tab.

The sidebar never shows a file under a folder it is not in. Open files from
outside the folder, and every open file when there is no folder, are listed
above the tree with the name of their own folder beside them.

`scripts/bundle-macos.sh` declares Python scripts in `Info.plist`, with the
rank "Alternate": Stoke is offered for them without becoming their default.

## Running programs

`src/run.rs` works out how a file is run, as a list of steps: one for a
script handed to its interpreter, two for a language that is compiled first.
`src/runner.rs` starts them one after another, each only if the one before it
succeeded, with pipes for standard input, output and error. Only the last
step, the user's own program, is given what they type.

Tools are looked for by name on `PATH` and then in `~/.cargo/bin` and, on
Unix, `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/bin` and `/bin`, because an
app started from the Finder gets a `PATH` with none of those on it. Only a
full path is searched. A relative one would mean the folder Stoke happens
to be in, and on Windows `/usr/bin` would mean a folder at the root of the
current drive, which any user of the machine may create.

A C or C++ file is compiled with `-x c` or `-x c++`, so the language does not
hang on how the file's ending is spelt. A header is not run at all.

A Rust file is run with `cargo run` only when it sits in the `src` of the
nearest folder above it that holds a `Cargo.toml`, and, on Unix, only when
that manifest belongs to the person running Stoke. Then the output says that
the project is being run and where it is. A Rust file anywhere else is
compiled by itself, even with a manifest in some folder above it: that
manifest may be another project's, or in a shared folder such as `/tmp`
another person's, and Run must not build and start that in place of the file
in front.

A compiled program is written to Stoke's cache folder in the user's home and
deleted when the run ends, also when the run is stopped while still compiling.
The folder is made only when something is compiled, so a Python run does not
depend on it. It is not written to the shared temporary folder,
where another user of the machine could swap the file between the build and the
run.

Stoke runs a file with the tools already installed and installs none
itself. When one is missing, `src/install.rs` supplies two lines for the
output pane: what is missing, and the usual way to get it on that system. The
second line ends with the command or address itself, so that it can be
selected and copied.

macOS keeps a stand-in at `/usr/bin` for Java and for the compilers when they
are not installed: running one only prints an offer to install the real thing.
For those paths the search asks `/usr/libexec/java_home` or `xcode-select -p`
whether the real tool is there, and counts a stand-in as missing.

`src/tone.rs` finds the file and line a line of output points at, in the forms
Python, clang, gcc, javac, rustc, Ruby and bash use, so that clicking a
compiler's error jumps to it. A path that is not absolute is taken relative to
the folder the step ran in. A path on another machine (`\\server\share`) is
never taken for a place to jump to, in any spelling of its two leading
slashes, because looking it up would make the system contact that machine on
the say-so of a line of output. The disk is asked about a line once, when the
line is complete, and the answer is kept with the line. One thread per pipe reads raw chunks, not
lines, so a prompt printed without a newline appears at once. The UI drains at
most 512 chunks a frame, so a program that prints in a tight loop cannot stall
it. The output pane keeps the most recent 8,000 lines.

Stop ends the program and everything it started: the command a shell script
is in the middle of, a compiler's linker, a server a script left running. On
Unix every step runs in a process group of its own and the whole group is
killed. On Windows `taskkill /T` is asked to do the same, which has not been
tried on a real machine. Closing the window does what Stop does.

## Reading view

Prose (Markdown, text files, a `LICENSE`) opens to be read, not edited.
`src/reader.rs` draws it in the content layer, in place of the editor: one
centred column no wider than 760 pt, under a line that names the file and says
how long it is. For a prose tab the toolbar's Run button becomes Edit or Read.

Markdown is drawn by the `egui_commonmark` crate. Three things are Stoke's
own. Python code blocks are coloured by `src/lexer.rs`, so code looks the same
in a document as in the editor. The app's theme forces a single text colour,
which is lifted inside the page so that links and bold text can differ. And
links do not go straight to the system: `reader::link_target` lets through
web and mail addresses, opens a file beside the document in Stoke, and drops
everything else, because a `file:` or custom-scheme link could start another
program.

Pictures are read by `src/pictures.rs`, not by the toolkit's own file loader,
which is left out of the build. That loader reads whatever path a document
names, of any size, including a device such as `/dev/zero`. Stoke's reads
only an ordinary file of at most 16 MB whose real location, after following
`..` and symbolic links, is inside the document's folder. Nothing is fetched
from the web.

The folder is never read out of a picture's address, because a document could
then write an address naming any folder as its own. The reading view registers
each document's folder with the loader and gets back a key that is random for
every run of the app; the address carries the key, and the loader looks the
folder up. Size and kind are checked on the file once it is open, not only on
its path beforehand.

Plain text keeps a fixed-width face, since it lines things up with spaces, and
wraps to the column.

## Colour

The window is grey apart from the code, and colour is added only where it says
something. There are three places.

A file's kind has a colour (`Theme::kind` in `src/theme.rs`, kinds in
`src/kind.rs`), used on its icon in the sidebar, on its tab and in the file
sheets. Each kind also has its own icon shape, so the colour is never the only
cue.

In the sidebar, the lines joining a folder to its entries are grey, except for
the folder that holds the file being edited, whose lines take the accent
colour.

In the output pane, `src/tone.rs` decides what each line is: part of a
traceback, the line naming an exception, a warning, a log line at some level,
or ordinary output. It judges every line on its own, because the pane lays out
only the lines on screen. Log levels are matched in capitals near the start of
a line, as `logging` writes them, and only on standard error, so a program
that prints the word "error" is left alone.

## Table view

A CSV or TSV file opens as a table (`src/table.rs` reads it, `src/grid.rs`
draws it). It is a view, as the reading view is: the text stays the one copy
of the data and is edited as text.

`src/table.rs` reads the file once with the `csv` crate, which reads what
spreadsheets write: quoted cells, and commas and line breaks inside them. It
keeps only where each row starts. A row's cells are read when the row comes
on screen, and remembered, so a large file costs little memory and a frame
costs only the rows in view. The first 200 rows size the columns and say
which hold numbers.

A file cannot make the table arbitrarily wide or a cell arbitrarily long: 200
columns are shown, and 300 characters of a cell.

## Workbooks

An Excel workbook is shown and never changed. A library that writes the
format keeps only the parts of a file it understands, so saving through one
could quietly drop a chart, a macro or a format. Stoke leaves the file alone,
and a workbook's tab refuses to be saved: the tab holds no text, and writing
that nothing would empty the file.

A workbook is a zip of XML, and one can be built to cost far more time and
memory to read than its size suggests. So the window never reads one itself.
It starts a second copy of Stoke with `--read-workbook <file>`
(`src/book.rs`). That helper reads the file (`src/office.rs`), writes the
sheets to its output and ends. The window waits on another thread and stops
the helper if it runs for more than 10 seconds, uses more than 1 GB, or
writes more than it is allowed to. macOS will not hold a process to a memory
limit, so the helper is weighed from outside with `ps` while it runs; on
Windows only the time and output limits apply. A workbook built to do harm
can at worst make its own tab say that it could not be read.

The helper takes a sheet's cells one at a time (`calamine`'s cell reader) and
never lays a sheet out whole: two cells a million rows apart would make that
17 thousand million cells. Each sheet becomes comma-separated text, cut off at
200,000 rows, 200 columns, 24 MB a sheet and 64 MB a workbook. The window
draws that text with the table view it has for CSV. Only `.xlsx` and `.xlsm`
are read: the older formats can only be read whole.

What the helper sends is not taken on trust either, since it has been reading
a file that may have been made to mislead it. A sheet's name is cut to 100
characters on one line, by the helper and again by the window: a name is
drawn on a tab every frame, and one a megabyte long would cost the window
hundreds of megabytes to lay out.

## Word documents

A `.docx` file is read by the same helper, started with `--read-document`,
under the same limits. `src/word.rs` reads the one part of the zip that holds
the text, a piece at a time as it is unpacked, and writes Markdown: a heading
for a paragraph in a heading style, marks for bold and italic runs, a list
item for a numbered or bulleted paragraph, a table. The window shows that in
the reading view it has for Markdown files.

A document must not be able to write Markdown of its own. Every character of
its text that Markdown could read something into is escaped with a backslash,
and anything that would end a line becomes a space. The comma, the full stop
and the quote marks are left alone: Markdown reads nothing into them, except
a full stop after a number at the start of a line, which is escaped there,
and escaping them would break every sentence into pieces for the window to
draw one by one. So the only links,
pictures and structure in what the window draws are the ones `src/word.rs`
put there, and it puts in no links and no pictures. A field's instruction and
deleted text are not part of what a document says, and are left out.

Bold and italic marks are written only where Markdown will take them for
marks, and a list item is set in one step further than the item before it at
most, since Markdown would take a larger step for code. Formatting a
paragraph had before a tracked change, and text that was moved away, are
left out. A document is cut at a megabyte of text, because the reading view
draws the whole document every frame.

The tab's text is then Stoke's rendering of the document, not the document.
Like a workbook's tab it refuses to be saved, since saving it would put
Markdown where the document was.

## Files handed to other apps

A presentation, a PDF, a Word document or an older spreadsheet is not shown.
Its tab says what it is and offers **Open in App**, which hands it to the
program the system uses for it, and on macOS **Quick Look**. A workbook's tab
has **Open in App** as well, for changing what Stoke only shows.

Handing a file to the system is what a double-click in the file manager does,
and for some files that means running them. `src/outside.rs` therefore hands
over only a fixed list of document kinds, and only a file that really is one.
It finds where the file really is, since a name in a cloned folder can be a
link to a program, and the system runs what a link points at. It requires a
regular file whose own name has a listed ending, and whose first bytes are
those its kind starts with: a zip file's for the newer office formats, and so
on. Some systems choose the program by what is in a file, and would take a
script with a document's name for a script. The path that was checked is the
one handed over. A workbook with macros is handed over like any other, as a
double-click would: the spreadsheet program's own guard against macros is
what applies.

A file is taken for such a document only when it also starts as one. A
private key ends in `.key`, as a Keynote presentation does, and is text: it
opens in the editor like any other text. When the system has no app for a
document, the tab says so instead of doing nothing.

Files are opened through `src/files.rs`, which takes only a regular file. A
named pipe can be given a document's name too, and opening one the plain way
waits until something writes to it.

Like a workbook's, such a tab holds no text and refuses to be saved.

## Title bar

On macOS the system's title bar is made see-through and its text is hidden.
Stoke draws the icon and the window title in a strip of its own in the same
place. The window buttons stay the system's. The system's bar still lies over
the strip and moves the window. Everything else is laid out below it.

The icon and the title sit together in the middle of the strip, where the
system centres a window's title. They are not set beside the window buttons,
because in full screen the buttons are hidden, and a title parked beside them
is left beside nothing. A long title is shortened so that it stays clear of
the buttons, and of as much room on the right.

The strip is as tall as the system's bar, so the icon and title sit level with
the buttons. egui does not report that height, so it is a fixed 32 pt
(`TITLE_H` in `src/widgets.rs`), measured on macOS 27. Where the system's bar
is shorter, the icon and title sit a point or two low.

Windows and Linux draw their own title bar, which already carries the icon, so
the strip has no height there.

## Source map

| File | What it holds |
| --- | --- |
| `src/main.rs` | Entry point and window options |
| `src/app.rs` | Application state and every command |
| `src/app/view.rs` | Per-frame layout: content, then glass on top |
| `src/editor.rs` | Editor widget and code-aware key handling |
| `src/text_ops.rs` | Pure editing operations, with tests |
| `src/lexer.rs` | Python tokenizer, with tests |
| `src/grammar.rs` | Colours for every other language |
| `src/conf.rs` | Colours for settings files: `.env`, `.gitignore`, TOML, INI |
| `src/lang.rs` | Which language a file is in |
| `src/run.rs` | How each language is run |
| `src/install.rs` | What to say when a language's tools are missing |
| `src/highlight.rs` | Tokens to laid-out text, and search |
| `src/table.rs` | A CSV file read as rows and cells |
| `src/grid.rs` | The table view, for CSV files and for workbooks |
| `src/office.rs` | Reads a workbook's sheets, in the helper process |
| `src/book.rs` | Runs the helper within limits; a workbook open in a tab |
| `src/word.rs` | Reads a Word document as Markdown, in the helper process |
| `src/outside.rs` | Documents handed to the system's own app, and the checks before that |
| `src/files.rs` | Opens a file only if it is a regular file |
| `src/reader.rs` | The reading view for Markdown and text |
| `src/pictures.rs` | Loads a document's pictures, from its folder only |
| `src/kind.rs` | Kinds of file, for icons and colours |
| `src/tone.rs` | What each line of program output is |
| `src/glass.rs` | The glass renderer |
| `src/logo.rs` | The icon as drawn inside the window |
| `src/open_files.rs` | Files opened from the Finder or the Dock |
| `src/widgets.rs` | Materials, buttons, fields, rows, sheets, popovers |
| `src/overlays.rs` | Menus, command palette, file, confirm and prompt sheets |
| `src/explorer.rs` | Project tree |
| `src/runner.rs` | Child process, streamed output, standard input |
| `src/motion.rs` | Springs |
| `src/theme.rs` | Colours and material strengths |
| `src/fonts.rs` | System font lookup |
| `src/settings.rs` | Session file, and carrying it over from the app's old name, PyForge |
| `scripts/icon.py` | Draws the icon and exports it |
| `scripts/bundle-macos.sh` | Builds `Stoke.app` |
