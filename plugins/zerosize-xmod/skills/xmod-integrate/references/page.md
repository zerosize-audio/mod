# The XMOD page

`zerosize-xmod-ui` draws the page with `zerosize-ui`, in the skin that the synth has installed. Do not set a colour, font or
size.

```rust
use zerosize_ui::{Header, metrics};
use zerosize_xmod_ui::Xmod;

/// In the editor's frame, when the XMOD tab is selected. The page replaces the header's readouts and tools with its own.
fn xmod_tab(ui: &mut egui::Ui, page: &mut Xmod) {
    let content = metrics::content_rect(ui.max_rect());
    Header::new("VXT").show(ui, |ui| page.readouts(ui), |ui| page.tools(ui));
    page.show(ui, content);
}
```

- **Place the tab** after the synth's own modulation or routing page, and call it `XMOD`.
- **Find every place that knows a tab by number** before you insert one: `match page`, "go to SETUP" buttons, the list
  of tabs, 3D backgrounds, screenshot tools, tests. Search for the numbers, not only for the names.
- **Show the page always**, also on a synth that has no firmware loaded yet: its neighbours still play.
- **Keep the `Xmod` next to the `Panel`, not in the editor.** It holds a clone of the `Panel`, and a synth leaves the studio
  only when the last clone is gone. An editor that stays open while the host loads another project would keep the old synth
  in the studio. In `templates/seat.rs`, store `(Panel, Xmod)` together.
- **Before the host has set up audio** there is no panel. Draw one line of text that says so.
- **Repainting:** the page asks for it by itself while it is shown.

Test without a window: with `run_ui` of an `egui::Context` that has the skin installed, draw two frames with two synths and a route between
them, and check that shapes come out. Call `textures_delta.clear()` on each output, or egui panics in a debug build. Then drop
the seat, and check that the neighbour counts one synth less.

## Without `zerosize-ui`

There is nothing to do. The synth's ports show up on the page of every other synth, and routes to it can be made there. If
the plugin has an `egui` interface of its own, `Panel` offers everything the page uses: `instances`, `routes`, `connect`,
`put`, `remove`, `undo`, `status`.
