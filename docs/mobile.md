# Mobile view (air/OS Mobile)

When air/OS Mobile (`MobileShell`) is running, DeckCraft's window switches to
a touch layout built with Mobile Kit (version 3;
`apps/deckcraft-haiku/native/mobile-kit/MobileKit.h` is a copy of air/OS's
`headers/os/MobileKit.h` for older sysroots). The layout takes after Keynote
on the early, skeuomorphic iPad: brushed-metal bars, glossy buttons and
segments, grouped tables, and the system's action sheets and toasts. The
other Crafts use the same scheme.

The session, commands, dialogs and file panels are the desktop's; only the
drawing changes. Leaving the shell puts the ribbon, slide panel, notes, zoom
and view back as they were, and the window frame saved for the next launch
is the desktop one.

## Layouts

A window narrower than 18 touch targets (810 pixels at the default
font size) gets the phone layout; wider ones the tablet layout.

| | Tablet | Phone |
| --- | --- | --- |
| Top bar | **Documents**, the title, Undo, Redo, Notes, Format, Insert, Play, ⋯ | **Documents**, the title, Undo, Redo, Play, ⋯ |
| Slides | A filmstrip down the left | Upright: a grid of slides under the slide; sideways: a strip |
| Slide | Fitted to the space left; a tap selects | Fitted to the width |
| Tools | A column on the right (Insert, Format, Notes), with **Done** | A bottom bar of Slides, Insert, Format and Notes segments; each opens a bottom sheet with **Done** |

- **Slides** (phone): New (a layout chosen in a native sheet), Duplicate,
  Skip and Delete, and every slide in a grid.
- **Insert**: text box, picture, table, chart, video and audio; shapes;
  a new slide of any of the master's layouts.
- **Format**: Style (the selection's Format Shape pane, or the slide's
  background), Text, Design, Transition and Animate pages, from the ribbon's
  tabs and the desktop's panes.
- **Notes**: the slide's speaker notes.
- In the navigator a tap goes to a slide; a tap on the current slide (or a
  long press) opens its native sheet: Play from Here, Duplicate, Skip,
  Cut, Copy, Paste and Delete (red). **+** adds a slide.
- **⋯**: New Presentation, Open…, Save, Save As…, Export…, Print…, Find…,
  Settings… and Close Presentation (red).
- **Play** shows the slide show over the window (no presenter view: one
  screen). A tap or a swipe goes on, a swipe the other way back; the round
  ✕ in the corner ends the show.

### Start screen

**Documents** shows the presentations list: the open presentations, New
Presentation, Open… (the file panel), the sample presentation and the recent
files. With a presentation open its bar has an **Editor** back button.

### Touch

- A tap is a click: it selects; a long press is a double click (it edits a
  text box's text). On the slide a sideways swipe goes to the next or
  previous slide, unless it starts on the selection: then the drag moves the
  selected shapes (or, on a handle, resizes them). Elsewhere a finger
  scrolls.
- The keyboard comes up only while text is edited (not when a shape is just
  selected), and only once the finger has lifted, so the window getting
  shorter doesn't drag what was tapped.
- Status messages ("Saved", errors) are the kit's toasts.

## How it works

- `resources/DeckCraft.rdef` declares the support (`MOBV`).
- `native/host.cpp` and `native/mobile.h`: `BMobileKit::PrepareWindow` on
  the document window (`DC_WINDOW_MOBILE`); `B_MOBILE_VIEW_CHANGED` lifts the
  window's size limits and pushes `DC_MOBILE_VIEW` with `TargetSize()`;
  `dc_host_mobile_skin` passes the current skin's colours;
  `dc_host_action_sheet` opens an `ActionSheet` whose answer (or -1) comes
  back as `DC_SHEET_ANSWER`; `dc_host_toast`. While mobile the canvas view is
  `B_INPUT_METHOD_AWARE` only while the interface has a caret, which brings
  the shell's keyboard up and down; window moves, resizes and zooms wait for
  the desktop, and full screen is the space the shell gives.
- `src/shell.rs` turns the events into `SlideApp::set_touch`,
  `touch_sheet_answer` and `touch_input` calls and shows what
  `touch_requests` asks for.
- `crates/ui-egui/src/touch/` draws the layout: `chrome.rs` is the Mobile Kit
  look in egui (the same file in each Craft), `mod.rs` DeckCraft's layout.
  `app.rs` hands the window to it when it is on. Kept apart so merges from
  upstream stay easy.

## Known gaps

- No pinch: the shell sends no pinch gesture, so zoom is the slide fitted to
  its space.
- The shell locks a mostly sideways or mostly upright drag to that axis, so
  a shape dragged nearly straight moves straight.
- Dialogs (Export, Print, Settings) are the desktop's, sized for a mouse.
- A dragged shape trails the finger by 15 to 30 pixels (300 pixels of finger
  move it about 270), and a drag that starts where another shape lies on top
  of the selection moves that shape, as a click there does on the desktop.
