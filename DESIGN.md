---
name: FastRec
description: Local-only Windows clipper for games and the desktop
source-of-truth: src/ui_kit/theme.rs
colors:
  bg: "#100f15"
  side: "#08070b"
  surface: "#191720"
  raised: "#24212f"
  hover: "#302c3e"
  popover: "#1d1b26"
  line: "#3a354a"
  line-soft: "#24212e"
  text: "#f7f5ff"
  text-muted: "#bab5c9"
  text-dim: "#827c96"
  primary: "#f7f5ff"
  on-primary: "#100d18"
  danger: "#ff4d4d"
  danger-bg: "rgba(255,50,50,0.16)"
  favorite: "#c4a6ff"
  accent-default: "#9b70ff"
  accent-button: "#8052ef, white letters"
typography:
  caption: "Segoe UI 12 regular"
  body: "Segoe UI 13 regular"
  label: "Segoe UI Semibold 13"
  title: "Bahnschrift 16"
  heading: "Bahnschrift 22, readings on a dial larger"
  section: "Segoe UI Semibold 11, uppercase"
rounded:
  sm: "6px"
  md: "9px"
  lg: "16px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "20px"
  xxl: "24px"
sizes:
  button: "34px (28px small)"
  dialog-width: "360px"
  toggle: "34x20px"
icons: "Phosphor Fill (egui-phosphor), 18px, grey"
---

# FastRec design

The tokens above mirror `src/ui_kit/theme.rs`. If the two disagree, the code
wins; update this file in the same change.

## The idea

FastRec keeps the last seconds, so it looks like the thing that measures them: a
stopwatch, in three colours: black dials, white marks, and **one purple hand that points
at what counts now**. Four parts carry it, all from `ui_kit::dial`:

- **The dial** on Home. A turn is the length of a clip. The hand is this moment, and
  the marks behind it are the seconds a clip would have, the oldest ones dimmest.
- **The ruler** along the column at the left. Its hand slides to the open page; there
  is no other sign for it.
- **The gauges** at the bottom of Home. The ruler above each shows a share: how
  full the storage is, how many clips are from this week.
- **The logo**: an F whose middle bar is the dot of "recording".

Titles, times and other readings are in Bahnschrift, the letters of gauges and road
signs, which is part of Windows. The rest is Segoe UI.

Every mark means something. Do not use rulers as decoration.

## Principles

1. **Tone, not outlines.** Panels are told apart by background shade
   (`bg` → `side` → `surface` → `raised`). Borders are only used on floating
   layers: dialogs, menus, popovers.
2. **Black and white chrome, colourful content.** Navigation, buttons and icons are
   black, grey or white. Colour comes from clip thumbnails and game art.
3. **One accent, used sparingly.** Purple (`#9b70ff`) is the hand: it marks
   what is on or chosen (switches, ticks, the picked tile or filter, the open
   tool) and the main action of a screen. Sliders and handles are white, other
   buttons white or grey. The editor's tracks have a hue each, see
   `theme::track`. Red only for record and delete, gold for favourites.
4. **Weight for hierarchy.** Titles use Bahnschrift, labels Segoe UI Semibold; body text
   is regular and muted. No all-caps except the small side-panel section labels.
5. **One spacing scale.** 4 / 8 / 12 / 16 / 20 / 24. No other gaps.
6. **Filled icons.** Phosphor Fill only, 18 px, through `ui_kit::icons` names.

## Layout

- **Column** (left): Home, Library, Screenshots, Projects, Favorites, Trash; at the
  bottom reports, Storage and Settings. With names from 1180 px on, only icons below.
- **Top bar**: what is recorded, hotkeys shown as keycaps, quality, microphone, search.
- **Clip grid**: thumbnail with the info below it (title, game, length, age).
- **Opening a clip**: a pop-up over the library with the player, the audio
  tracks (tick to include) above the trim strip, and an "Edit" button. "Mixer" opens
  a card over the strip with a fader for each track.
- **Editor**: fills the window. Tools on a narrow rail with a panel beside
  it, the picture in the middle, settings of the selection on the right, the
  timeline below. Tracks run from edge to edge: text, videos on top,
  the main video with its sound, music. An empty track only opens while a
  video is dragged up. Selected things get a white frame with a grip at each end. Sound is
  drawn from the middle of its lane, up and down.
- **Settings**: nine pages in three groups, some with tabs, each a card or two of rows
  separated by `line-soft`. Descriptions are one short sentence.
- **First-run setup**: a stopwatch with the steps below it on the left, one step's content
  on the right. The hand goes on with each step, and the last one is a real first clip. No
  account, no sign-in.
- **Setup**: the same stopwatch on the left, whose hand shows how far it is.
- **Notifications** (clip saved, export done): bottom centre.

## Components (all in `src/ui_kit/`)

| Component | Use |
|---|---|
| `Button::primary` | The main action. White. At most one per view. |
| `Button::secondary` | Other actions. |
| `Button::ghost` | Low-emphasis actions. |
| `Button::danger` | Delete, Discard. Soft red. |
| `ConfirmDialog` | Every confirmation. Title, message, actions stacked full-width with the main action on top. Enter confirms, Esc and backdrop cancel. |
| `Toggle` | On/off settings. Accent when on. |
| `fader` (in `ui/pages/widgets`) | A volume in dB: marks like on a stopwatch, a hand to drag, 0 dB as the longest mark, and the level above it. |

## Writing

- Dialog titles are questions about the result: "Delete 3 clips?",
  "Discard your edits?".
- Buttons name the action: "Delete", "Discard", "Keep editing". Never "OK",
  "Yes" or "No".
- Sentence case everywhere ("Start recording", not "Start Recording").
- Every visible string goes through `tr_ui`; add German and Greek entries to
  `src/i18n/texts.rs` in the same change.

## Don'ts

- No coloured outlines, glows or gradients on controls.
- No accent-coloured buttons.
- No raw `Color32::from_rgb` or literal sizes in screens; use `theme`.
- No telemetry, accounts or cloud prompts.
