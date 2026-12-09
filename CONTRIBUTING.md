<p align="center">
  <img src="assets/icon-256.png" width="64" height="64" alt="PyForge icon">
</p>

<h1 align="center">Contributing</h1>

Thanks for looking. This file covers setting up, what to check before you open
a pull request, and how to report a bug.

## Set up

1. Install Rust 1.95 or newer and a Python 3 interpreter. The
   [README](README.md#install) lists what each system needs.
2. Fork the repository on GitHub and clone your fork.
3. Build and run:

   ```sh
   cargo run
   ```

   A debug build is fine for development. Dependencies are compiled with
   optimisation even in debug builds, so the interface stays responsive.

[docs/DESIGN.md](docs/DESIGN.md) explains how the code is organised and why.

## Before you open a pull request

Run the same four checks that CI runs:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

If you changed anything visible, also check it by hand:

1. In both appearances. Switch with **Dark Appearance** in the **⋯** menu.
2. With **Reduce Transparency** on. Every glass surface has an opaque
   stand-in, and it should still look right.
3. With the output pane open and closed, and the sidebar shown and hidden.

If you changed `src/text_ops.rs` or `src/lexer.rs`, add a test next to the
existing ones. They are plain unit tests and take a second to run.

Then:

1. Make a branch for your change.
2. Keep the change to one thing. Two fixes are two pull requests.
3. In the description, say what the change does and how you tested it. A
   screenshot helps for anything visual.

For anything large, open an issue first and describe what you have in mind, so
the work is not wasted if it does not fit.

## Changing the design

New controls should follow the rules in
[docs/DESIGN.md](docs/DESIGN.md#guidelines-applied). The two that are easiest
to break:

- Glass is for controls. Do not put it behind code or program output.
- Keep nested corners concentric. Work out the inner radius as the outer radius
  minus the padding, and say so in a comment.

To change the icon, edit `scripts/icon.py` and run it. It needs `rsvg-convert`
and Pillow, and rewrites everything in `assets/`. PyForge also draws the icon
inside its window, and `src/logo.rs` records how much empty margin the image
has. `cargo test` fails if a redrawn icon no longer matches it.

## Reporting a bug

Open an issue with:

1. Your operating system and version.
2. What you did, what you expected and what happened.
3. Anything PyForge printed to the terminal. Start it from a terminal with
   `cargo run --release` to see its output.
4. For anything that looks wrong, a screenshot, and whether it still happens
   with **Reduce Transparency** on.

## License

By contributing you agree that your work is released under the
[MIT license](LICENSE) that covers the project.
