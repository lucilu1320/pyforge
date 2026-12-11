<p align="center">
  <img src="../assets/icon-256.png" width="64" height="64" alt="PyForge icon">
</p>

<h1 align="center">Design notes</h1>

How PyForge is put together, and why. Read this before changing anything in
`src/glass.rs`, `src/widgets.rs` or `src/editor.rs`.

## Two layers

Apple's guidance separates an app into a content layer and a layer of controls
that floats above it. PyForge follows that split exactly.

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

| Guideline | In PyForge |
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
launches PyForge, it arrives during start-up, before the window exists.

eframe would normally make and run the event loop itself. PyForge makes it in
`src/main.rs` instead, so that it can start listening first. winit, eframe's
windowing layer, sets its own application delegate and stops the app if that
delegate is replaced, and the delegate has no method for opening files. So
`src/open_files.rs` adds that one method, `application:openURLs:`, to winit's
delegate class. The paths wait in a queue until the app takes them, and are
then opened like files dropped on the window.

`scripts/bundle-macos.sh` declares Python scripts in `Info.plist`, with the
rank "Alternate": PyForge is offered for them without becoming their default.

## Running programs

`src/runner.rs` starts `python -u <file>` in the file's folder, with pipes for
standard input, output and error. One thread per pipe reads raw chunks, not
lines, so a prompt printed without a newline appears at once. The UI drains at
most 512 chunks a frame, so a program that prints in a tight loop cannot stall
it. The output pane keeps the most recent 8,000 lines.

Stop kills the process. Closing the window does the same.

## Reading view

Prose (Markdown, text files, a `LICENSE`) opens to be read, not edited.
`src/reader.rs` draws it in the content layer, in place of the editor: one
centred column no wider than 760 pt, under a line that names the file and says
how long it is. For a prose tab the toolbar's Run button becomes Edit or Read.

Markdown is drawn by the `egui_commonmark` crate. Three things are PyForge's
own. Python code blocks are coloured by `src/lexer.rs`, so code looks the same
in a document as in the editor. The app's theme forces a single text colour,
which is lifted inside the page so that links and bold text can differ. And
links do not go straight to the system: `reader::link_target` lets through
web and mail addresses, opens a file beside the document in PyForge, and drops
everything else, because a `file:` or custom-scheme link could start another
program.

Pictures are read by `src/pictures.rs`, not by the toolkit's own file loader,
which is left out of the build. That loader reads whatever path a document
names, of any size, including a device such as `/dev/zero`. PyForge's reads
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

## Title bar

On macOS the system's title bar is made see-through and its text is hidden.
PyForge draws the icon and the window title in a strip of its own in the same
place, beside the window buttons, which stay the system's. The system's bar
still lies over the strip and moves the window. Everything else is laid out
below it.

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
| `src/highlight.rs` | Tokens to laid-out text, and search |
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
| `src/settings.rs` | Session file |
| `scripts/icon.py` | Draws the icon and exports it |
| `scripts/bundle-macos.sh` | Builds `PyForge.app` |
