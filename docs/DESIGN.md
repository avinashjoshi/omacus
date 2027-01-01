# Omacus design language

One look for the desktop app, the web app at `app.omacus.com`, and the website. Calm, precise, and quiet enough that the page someone is writing stays in front.

Screenshots of the pass that introduced this guide live in [`docs/design/`](design/): `before-*` and `after-*` for the desktop editor, settings, about, and the replace dialog, in light and dark; `after-picker-*` and `after-hover-*` for the autocomplete popup and a value card; `web-settings-*`, `web-about-dark`, and `web-home` for the web shell and the site.

## Where the tokens live

The code is the source of truth. The guide describes it. If they disagree, change the guide or the tokens in the same commit.

| Surface | Source |
| --- | --- |
| Desktop colors, type, spacing, radii | `src/theme.rs` (`Theme`, `token`, the border mix, danger and warning) |
| Desktop frames, buttons, switches, egui visuals | `src/design.rs` |
| Website and web shell | `site/css/tokens.css`, imported first by `site/css/site.css` |
| Apple notebook | `apple/Omacus/Theme.swift`, with light and dark app colors generated from `site/css/tokens.css` by `apple/palette.py` |
| Android notebook | `android/tokens.py` generates Android day and night resources, spacing, radii and type from `site/css/tokens.css` |
| Which app theme is on | `documentElement.dataset.appTheme` (`light`, `dark`, `paper`, `dusk`) |

`site/app/app.js` does not set color literals. It sets `data-app-theme`, and reads `--app-bg` for the theme-color when a theme is chosen, so the status bar is the same solid colour as the page. Auto keeps the light and dark `theme-color` tags. Built-in palettes in `tokens.css` are checked against `src/theme.rs` by `tests/check_design.py` (borders included). A hardcoded `Color32::from_rgb(…)` or `hex("#…")` outside `src/theme.rs`, or a hex color in any other file under `site/**/*.css`, fails CI. A justified exception is a `design-allow` comment on that line, or a path in `tests/design-allow.txt`.

A swatch painted from a calculated color (`Color32::from_rgb(r, g, b)` with variables) is not a token. Leave it.

The marketing site keeps its own gold on near-black (`--accent`, `--bg`). That palette is not an app theme. The homepage demo uses the real dark app theme (`--app-*` on `:root`), so a screenshot of the product matches the product.

## Principles

**Calm.** One accent. Secondary text is quieter than the page, never a second brand color. Borders are a mix of text and background, not the selection color.

**Premium.** Aligned type, an 4px grid, one radius scale, one shadow. Nothing is outlined in the selection wash.

**Private.** The interface does not ask for an account, and it does not decorate itself with other people's data. Empty states and About say, in plain words, that pages stay on this computer.

**Fast.** The desktop app paints the next frame. It does not animate layout. The web shell may fade a color in 120ms. The editor, the answer column, and dragging a page do not animate.

**Content first.** The page is the product. Chrome (sidebar, toolbar, settings) gets out of the way. Answers use the accent so they read as results, not as another sentence.

## Voice and microcopy

Plain words. Sentence case. Say "page", not "sheet", in anything a person reads.

- Buttons are verbs: "Save", "Choose folder…", "Delete". An ellipsis means another step, not a pause.
- One short description under a setting. It says what the choice does, not how the widget works.
- Errors say what happened and, when we know, what to do. No codes, no "oops".
- Don't invent section labels in all caps. "Pages" and "Recently deleted", not "PAGES".
- Don't use "simply", "just", or product jargon ("surface", "token", "modal") in the interface. Those words belong in this guide.

### Release notes

The updates page, the Atom feed, GitHub releases, and What's new in the app use the same words. Write them for someone using Omacus.

- Benefit first. A short title, then one or two sentences. "Lock pages and folders with a password." "A cleaner, calmer look."
- Plain words. No pull request numbers, no commit subjects, no CI, workflow, or tooling names.
- A release that only changes how updates ship says "Behind-the-scenes improvements to how updates ship", and is folded under the neighboring entry.
- A Details link to the full change list is enough for the history.
- Examples use made-up pages: Trip Budget, Groceries, `@trip.total`. Never a real person's names or figures.

## Color

Roles, not one-off hex values. Each built-in theme defines the role. Custom and Omarchy themes derive the same roles from the file they load: `text_secondary` and `text_muted` mix toward the background, `border` uses the mix constants below.

| Role | Rust | CSS | Use |
| --- | --- | --- | --- |
| Background | `background` | `--app-bg` | The page, the top bar, and the safe areas |
| Surface | `surface()` / `sidebar` | `--app-side` | Sidebar, dialogs, popups, setting cards |
| Border | `border()` | `--app-line` | Hairline around cards, fields, menus |
| Border, strong | `border_strong()` | `--app-line-strong` | Hovered controls, separators that must show |
| Text | `text()` / `foreground` | `--app-fg` | Titles and body |
| Text, secondary | `text_secondary()` / `dim` | `--app-dim` | Descriptions, idle sidebar rows |
| Text, muted | `text_muted()` / `comment` | `--app-comment` | Section labels, hints, comments in the page |
| Accent | `accent` | `--app-accent` | Answers, the cursor, primary buttons, links, focus |
| On accent | `on_accent()` | `--app-on-accent` | Label on a primary button |
| Selection | `selection` | `--app-sel` | The open page, a selected menu row |
| Hover | `hover` | `--app-hover` | Row and button hover |
| Danger | `danger()` | `--app-danger` | Errors, destructive buttons |
| Warning | `warning()` | `--app-warning` | A warning that is not a failure |
| Answer | `accent` | `--app-accent` | A result. Dim it when it is stale or just copied |

Syntax colors (`keyword`, `variable`, `defined`, `number`) stay inside the editor. They are not UI chrome. `defined`, `variable`, and `keyword` are three different colors.

### Built-in themes

Backgrounds are pinned. Light `#ffffff`, dark `#1a1b26`, paper `#f6f1e7`, dusk `#1c2433`.

Text, secondary text, muted text, the accent, danger, and warning each clear WCAG AA (4.5:1) against the background. The label on a primary or destructive button clears AA against that fill. `tests` in `src/theme.rs` lock this.

Borders are mixed, not picked by hand:

| Constant | Value | Themes |
| --- | --- | --- |
| `BORDER_MIX_DARK` | 0.22 | Dark, dusk |
| `BORDER_MIX_LIGHT` | 0.20 | Light, paper |
| `BORDER_STRONG_DARK` | 0.36 | Dark, dusk |
| `BORDER_STRONG_LIGHT` | 0.34 | Light, paper |

`mix` is `foreground * t + background * (1 - t)`, each channel rounded half away from zero. The CSS file stores the result. Don't invent a third border color.

Danger is `#f7768e` on dark themes, `#a61b1b` on paper, `#b42318` on the plain light theme. Warning is `#e0af68`, `#7a5200`, and `#9a6700` the same way.

### Website palette

Gold `#f0a12a` on near-black `#090909`. Text `#ecebe8`, secondary `#b8b6b1`, muted `#9a9893`. Use `--bg`, `--text`, `--line`, `--panel`, `--accent`. Don't point marketing chrome at `--app-*`.

The updates page follows the system. In light mode the same roles sit on warm paper (`#f6f5f2`), and the gold is darkened (`#965f09`, links `#8a5608`) so a label on the button and a link on the page both clear WCAG AA. Those values live in `tokens.css` on `html[data-page="updates"]`. The rest of the marketing site stays on near-black.

### Print and PDF

Preview and PDF are ink on paper, not a screen theme. CSS print colors are `--print-*` in `tokens.css`. The PDF itself writes the operator strings in `src/pdf.rs` (`ANSWER_INK`, the body gray, and the code fill `0.96 0.96 0.95` with stroke `0.75 0.75 0.73`). Those bytes are covered by tests. Don't recolor a PDF to match the screen accent.

A page has a 40pt margin (0.55in, about 14mm) on every side. The footer rule and the page number sit inside that bottom margin, under the text. A fenced code block is Courier, the same width as the body, with 6pt of padding on the sides and 4pt above and below. Its fill is `--print-code` on the web and that gray in the PDF, and its edge is a hairline. A line longer than the measure wraps, including one long token. The web print stylesheet uses the same 0.55in page margin and clears the on-screen preview padding, so the two do not stack.

## Typography

The editor is monospace (JetBrains Mono, bundled, 16px). UI chrome uses bundled Inter, matching the web navigation; the website uses Inter for UI and JetBrains Mono for code and the demo.

| Step | Rust | CSS | Use |
| --- | --- | --- | --- |
| Caption | `TYPE_CAPTION` 12 | `--type-caption` 12px | Section labels, hints, footnotes |
| Body | `TYPE_BODY` 13.5 | `--type-body` 14px | Buttons, descriptions. The web shell rounds to 14 |
| Label | `TYPE_LABEL` 14 | — | Setting titles, sidebar rows |
| Title | `TYPE_TITLE` 16 | `--type-title` 16px | Dialog titles, the page title in a preview |
| Display | `TYPE_DISPLAY` 22 | `--type-display` 22px | The wordmark in About |

Weights: regular for body, medium is not a separate file on desktop. Don't bold a whole sentence to make it important. Use the title size, or the accent, once.

Desktop keeps the editor at 16px (`FONT_SIZE`) with 24px body rows. The width of an answer never sets the width of the page.

## Spacing

A 4px grid.

| Token | px | Typical use |
| --- | --- | --- |
| `SPACE_1` | 4 | Inside a tight row |
| `SPACE_2` | 8 | Between a title and its description |
| `SPACE_3` | 12 | Between stacked controls |
| `SPACE_4` | 16 | Card padding, dialog inset on the short side |
| `SPACE_5` | 24 | Page margin in the editor |
| `SPACE_6` | 32 | The gap before an inline answer (`GAP`) |

Paragraphs, lists, and the other blocks of body copy use `--prose-gap` (12px, about 0.7em of the 16.5px body, in the same range as `SPACE_3`). It is a length rather than `em`, so a heading that uses it does not widen the gap. A section heading keeps a larger step (`SPACE_5`, `SPACE_6`, or two of `SPACE_6`) so the break stays obvious. Text inside a card, and the lines of a list, stay tighter than `--prose-gap`.

`HIT` is 32. A button, a sidebar row, a switch's hit target, and a menu row are at least this tall. The sidebar's top bar stays 28 (`BAR_ROW`) so it lines up with the ⋯ above the page. The compact page list uses 28px rows on desktop and with a fine pointer; touch rows remain 44px. `BAR_ROW` remains 28 and `ICON_BOX` remains 24 so the header actions stay aligned.

## Radii

| Rust | px | CSS | Use |
| --- | --- | --- | --- |
| `RADIUS_SM` | 6 | `--radius-xs` | Small icon buttons |
| `RADIUS_MD` | 8 | `--radius-sm` | Buttons, fields, menu rows, popups |
| `RADIUS_LG` | 12 | `--radius-md` | Dialogs, cards, toasts |
| — | 16 | `--radius-lg` / `--radius` | Marketing cards only |

Don't introduce 4, 10, or 14. A pill (`--radius-pill`) is for a marketing chip, not an app control.

## Elevation

One shadow: offset `(0, 4)`, blur 18, no spread. Black at 80 alpha on dark themes and 28 on light themes (`design::shadow`). Dialogs, popups, and toasts use it. The editor, sidebar rows, and answer text do not.

The website maps the same idea to `--shadow-sm`, `--shadow-md`, and `--shadow-lg`, all mixed from `--black`.

A modal scrim is black at 160 alpha on dark themes and 96 on light (`design::backdrop`). One scrim for every dialog.

## Motion

| Token | Value | Use |
| --- | --- | --- |
| `--dur-fast` | 120ms | Color and background on the web shell |
| `--dur` | 180ms | A panel the website opens |
| `--ease` | `cubic-bezier(0.2, 0, 0, 1)` | Both |

Desktop paints immediately. Don't add a tween to egui.

Don't animate:

- The editor or the answer column
- A drag image
- Focus moving between fields
- Anything when `prefers-reduced-motion` is set (the web shell already cuts transitions there)

## Iconography

Icons are drawn strokes, 1.5px, inside a 24px box (`ICON_BOX`). Plus, sidebar, gear, folder, and the ⋯ share that stroke so they match in any font. Don't drop in emoji as chrome, and don't mix filled and stroked icons in one row.

A sidebar row's accent is a 3×16 bar on the open page. Leave that size alone.

## Components

### Buttons

Primary: accent fill, `on_accent()` label, height 32, radius 8, no border (`design::primary`). One primary button in a dialog.

Quiet: background fill, text color, 1px border, same height and radius (`design::quiet`). Cancel, "What's new", "Choose folder…".

Danger: `danger()` fill, `ink_on(danger)` label (`design::danger`). Delete, and delete forever. Not for "Replace" — that confirms an overwrite but stays a primary button.

Do: a verb, sentence case, a hover and a pressed state from `design::apply`.
Don't: a second accent, a button under 32px, or a primary button that is only an outline.

### Pages already on this device

During sync setup, a device with existing pages asks whether to bring them into sync or leave them here before any existing page is uploaded. Use the sync choice cards with their existing button styles. An empty library continues directly.

### Reset app

Settings offers Reset app… as a quiet action. The confirmation names what will be cleared on this device and says that synced copies stay on other devices. Cancel is quiet and confirming uses the danger button. Desktop quits after clearing its local data. The web app reloads with a fresh library.

Do: use the existing quiet and danger buttons. Don't: send page deletions to sync when resetting this device.

### Remove these pages

A sheet titled Remove these pages? It opens when another phone or computer has signed deletes for more than two pages that are still here. The sentence names the count. The page names are listed under it. Keep them is the primary button. Remove them is danger. Esc, the scrim, and closing the sheet keep the pages. The same deletes do not ask again after Keep them. One or two signed deletes still move those pages to Recently deleted without this sheet. A page that is only missing from the other list is not a delete: it stays, and it is sent across. Two Welcome to Omacus pages with the same text become one page. A different text stays its own page.

Do: Keep them as the one primary button. Use the dialog frame and the app tokens.
Don't: remove the pages before Keep them or Remove them. Don't ask for one or two pages. Don't fold two pages together because they only share a title.

### Inputs and rename fields

A resting field uses the border token. Focus is an accent ring (`design::field`), 1.5px, radius 8. The rename field and the handle field are single line, monospace, 16px.

The placeholder is an example or a short noun ("New name", "handle"), not instructions.

Do: put the error under the field, in `danger()`, at caption size.
Don't: turn the whole field red, and don't cover the word being renamed. The field sits just below the token.

### Toggles and selects

A setting row is a label and a one-line description on the left, the control on the right. The switch is 36×22 inside a 44×32 hit target (`design::toggle`). On is the accent; off is the hover fill with a border. The knob is `on_accent()` when on and the text color when off.

The theme select is a combo box, 148px wide, listing Auto, Light, Dark, Paper, Dusk, Omarchy, Custom. Don't replace it with a grid of swatches.

The stored values do not change meaning. "Hide the answers column" on means the column is hidden.

### App bar

The bar is a solid surface in the page background (`--app-bg`), the same colour as `theme-color` and the safe areas, with a strong border under it (`--app-line-strong`). It is fixed to the top edge and sits above the page and the drawer scrim. It pads by the top safe area, so the notch and the clock sit on that surface with no seam. The Home Screen status bar is `black-translucent`, which lets the page draw behind it; the bar paints an opaque colour over that whole strip. It is not blurred. The wordmark in a wide bar is a label, not a link. The website is linked from About. Buttons in the bar use the same fill as the bar. The bar has no Private lock. That note lives in About.

On the web, Pages stays at the left of the bar. The page name uses the interface face, without a slash. When both the list and a matching first-line heading are in view, don't repeat the heading above it. Keep the right end for status, optional actions and ⋯. The name yields space before a button does. Don't add a second bar when the status changes.

At 760px and below, keep Rename variable in ⋯ and on F2 without repeating it in the bar. Moving the caret onto a name must leave room for the page title, Device waiting, the update arrow and ⋯. Wider touch layouts also offer Rename variable directly.

On an iPhone where Omacus is on the Home Screen, the document is `100vh` and the shell is pinned to the top and bottom of the viewport, with `viewport-fit=cover`. A percentage height drops that edge-to-edge layout, and the dynamic viewport unit is wrong until the phone is rotated. A shell whose height is `100vh` and whose bottom is left unset stops short and leaves a band. The sidebar, its divider, the page, and the drawer scrim run to the screen edges. Safe areas pad the words, the buttons, and the version. They do not inset the boxes. The safe areas are measured again on launch, after a short wait, and when the window, the rotation, or the visual viewport changes. `html` and `body` use the page background. There is no separate canvas; the page is the shell.

A collapsed sidebar is a rail. Its column is the rail plus the left safe area, so the buttons sit clear of the notch and stay above the page. From 761 to 903px the web app shows the rail and opens the list over the note. At 904px and up, restore the person's choice of list or rail and leave at least 608px for the sheet when sizing the list. Don't save a temporary fit as a new divider position.

Use a split only when the browser reports two segments separated by a positive gap. Keep Pages on the left and the entire notebook on the right when spanning wide panels. In a narrow or stacked view keep the notebook and drawer together on the first panel. A continuous fold uses ordinary responsive widths.

With the keyboard up, an iPhone slides the page to show the caret and covers the bottom of it without resizing anything. The app follows: `--vv-top` is how far the page slid and `--kb` is how much the keys cover, both read from the visual viewport. The bar moves down by the first, and the shell pads by both, so the sidebar and the page end just above the keys and the bar stays at the top of what can be seen. The page's bottom padding shrinks by `--kb`, since the keyboard is already that room. A pinch-zoom is not a keyboard and changes neither. While the keys are up the sidebar is about half as tall, so it drops what it can spare: the version line hides, the home indicator's padding goes, and the pages may shrink to one row. Recently deleted keeps its whole row.

On the unfolded Duo, iOS can give the landscape web view the full width or reserve a status strip on its right. At the measured landscape aspect ratio of 951 × 669, the bar, Preview controls, and banners clear the camera by 80px. When the viewport ratio drops below 1.35, the app uses its normal padding. Upright, the status indicators sit at the right of the bar. The bar is 76px tall, with the rightmost 200px kept clear for those indicators. The page starts below the bar and uses the web view's full width.

Do: keep the bar opaque. No blur and no translucent fill. Keep the light and dark `theme-color` tags in step with `--app-bg`.
Don't: set the page name in the monospace face, paint the bar in `--app-side`, drop the border, or drop `black-translucent` (that insets the web view and leaves a band). Don't size the Home Screen shell with `100%` or `100dvh`, and don't take its height from the window at launch. The border is what separates the bar from the page. Don't put a Private lock in the bar.

### Sidebar footer

A labeled Settings row anchors the footer. About and the version are in Settings. Recently deleted sits immediately above the footer, outside the page tree, and follows the selected vault. Its count is omitted when empty. Device waiting keeps its own visible row; routine sync controls live in the vault picker.

On a phone the pages list is a full-width browser under the app bar, using the same vault picker as desktop. Its background runs to the top and bottom of the screen. A scrim covers the rest of the page, below the bar, and reaches the bottom edge. It does not cover the bar. The empty-page hint does not show through it. A closed drawer casts no shadow on the page. The shadow is there only while the drawer is open. A swipe in from the left edge opens it, and a swipe to the left, on the dimmed page or on the drawer outside a page row, closes it. The drawer follows the finger and the dimming follows the drawer, then it settles open or closed: past a third of its width, or a quick flick, is enough. A finger that rests for a quarter of a second before it moves is placing the caret or picking words, and the drawer stays put. A sideways drag on a page row still moves that page. A tap on the page beside the drawer closes it. That tap does not select text, move the caret, or open the keyboard. The page menu and a confirm question sit above that drawer, under the bar.

Do: say Settings in words, next to the gear.
Don't: a gear with no label, a version that is not the release in `Cargo.toml`, or a privacy paragraph in the footer.

### Page menu

The ⋯ menu is for the open page: Rename, Share link, Copy / Export, Handle, Lock or Unlock, Remove lock, Move to folder, and Delete. Copy / Export opens a second list: Copy with answers, Copy as Markdown table, and Preview. On the web that list also has Open in the desktop app. New page, New folder, Import, Settings, About, and the desktop download live in the sidebar or in Settings. A backup of every page lives in Settings, as Export everything.

Do: a row at least 32px. Arrow keys move through the list. Esc closes it, or steps back from Copy / Export. Back is a row, so a thumb can leave the second list.
Don't: put Settings, New page, or the storage note in the page menu.

### Vault picker

The sidebar has two rows: the selected vault name and chevron with Collapse at the far right, then a persistent search field with New beside it. Leave 8px between rows and breathing room before the compact page list. There is no separate search toggle. Escape clears the search. No boxed title or permanent status subtitle. The picker offers All pages, the current synced vault, and On this device when sync is set up. Without sync, it names On this device. Each picker row uses a title and a quieter description on separate lines, on desktop and web, describing whether pages sync or stay local; the selected row has a drawn check. Sync settings live below those choices. Collapse has its own sidebar icon outside the picker. Ctrl/Cmd+F opens Find in page above the editor; Ctrl/Cmd+J opens the page switcher; Ctrl/Cmd+, opens Settings. This version still supports one synced vault, not creation of additional synced vaults.

A single-vault view lists pages directly. All pages groups them by vault. Search filters the current view. Switching views does not move pages or change the editor. The New menu names the destination when All pages is selected. Local pages are assigned their membership before saving; folders currently belong to the synced vault. Recently deleted is scoped the same way, including Empty Recently deleted, and restore preserves ownership. App Settings remains independent of the selected vault.

Do: use the existing app colors, a 1.5px icon stroke, and a visible focus indicator. Keep 44px targets on touch screens. Keep the editor's font and geometry unchanged.
Don't: show placeholder vaults or a New vault action before multiple synced vaults are supported. Don't upload a local page as a side effect of creating or restoring it.

The inline page search is 32px tall on desktop and 44px with a coarse pointer. Use the proportional UI face, a 16px search icon, 32px leading inset, and an 8px radius. Its border becomes a single 1.5px accent outline on focus, without a second outer ring. Touch input text stays 16px to avoid browser zoom.

### Sidebar rows and folders

A page row is 28px on desktop and with a fine pointer, 44px under a finger, radius 8. Navigation uses the proportional UI face; monospace stays in the editor. The open page uses `selection` and the accent bar. Hover uses `hover`. Names that don't fit end in an ellipsis on one line. Folders indent and show a chevron. With section captions, the caption is the outer level. Pages under it sit one step in, and pages inside a folder sit one step further. A chevron lines up with the chevrons on that level, and a page name lines up with a folder name. Without captions, a page and a folder on the same level share that name column. Dragging draws a border in the accent around the target folder, and a small surface chip under the pointer.

The ⋯ on a row opens that row's menu in the top layer, above the sidebar and the page, beside the button. The whole menu stays on the screen.

In the web app, Recently deleted is one row under the pages: a chevron, the words, and the count. It is closed until it is tapped, and it remembers that. Open, its rows are set like page rows and scroll in their own box, at most about two fifths of the sidebar, so the pages keep the rest. On a touch screen the pages keep at least three rows. Tapping a deleted page on a phone closes the drawer and shows it.

Open, the first row is a quiet “Empty Recently deleted…”. It asks first: the question names the count and says it can't be undone, with a danger Delete forever button and Cancel. Delete forever on one deleted page uses the same danger button. With sync on, the question says that synced pages also leave Recently deleted on the other devices. The shared library keeps a permanent removal record so an offline device cannot bring the trash entry back. Deleting a page that can still be restored keeps the primary button.

Do: keep it one row while it is closed. Don't: list deleted pages in the open sidebar by default, or let them push the pages out.

On desktop, Recently deleted is also collapsed until opened. Open, it has a quiet “Empty Recently deleted…” button above its page rows. It opens a confirmation with a danger button and Cancel. Confirming permanently deletes the listed trash from this computer.

A fresh library opens on Welcome to Omacus. That page is the first row, above the Examples folder.

Do: keep the ⋯ column lined up with the buttons in the top bar.
Don't: wrap a name onto a second line, or paint the row border in the selection color. Don't leave the row menu inside the page, where the sidebar can cover it.

### Desktop page and folder options

Each row has a visible ⋯. Outline its target in the accent while keeping the selection fill and bar on the open page. Start the menu and dialog with the name, path and handle or page count. Rename page, Move to and Page settings come first; More keeps sharing, export and the other page commands. Rename variable belongs to the editor and F2. Preview the heading before replacing it. If the first line might be a calculation or a note, add a heading above it instead.

Use a `design::dialog_pad` frame with a scrollable body and a fixed action row. Keep the name field, destination and preview together. New folder lives beside New page in the + menu and inside Move to. An empty folder offers New page and Move a page here. Remove folder names the destination for its contents; Delete folder and pages names the count going to Recently deleted. Only offer Undo for the actual change, never a rollback of page text.

Page settings shows App default, Column or Inline. Folder settings previews Manual or A–Z for direct entries only. Both views stay on this device. Use the existing password and handle flows for separate changes.

Do: identify the row by its stable ID through a reorder, and keep the draft and selection in the editor.
Don't: reveal a locked title or handle, change password scope on a move, or create a folder before confirmation.

### Web page and folder options

The row’s ⋯ names its target and shows the path, with a page handle or folder count. An accent outline marks the target; the selection fill stays on the page being edited. Use the existing anchored menu on wide screens. On phones use a bottom sheet, inset from the safe edges and keyboard. A named dialog has a scrollable body and a separate action row. Cancel or Esc returns to Pages; opening or making a page closes the drawer. Undo takes the first tap.

Rename page previews a heading. Replace an explicit heading; otherwise add one above the existing text. Keep Rename variable at the caret. Page settings offers App default, Column and Inline; Folder settings offers Manual and A–Z for direct entries only. Use a segmented choice with a pressed state and a preview. These choices stay on this device. Name the password scope and keep the handle separate from the title.

Do: show the destination before creating a folder, offer New page and Move a page here when empty, and undo Create and move in one step. Show which items move up one level when removing a folder.

Don’t: use a row number or title as identity, show a locked page’s name or handle, or use Remove folder to send pages to Recently deleted. Delete folder and pages is a separate confirmation.

### Desktop Settings

At 800×470 or larger, keep a 224px rail beside one scrolling detail pane. Its 40px rows use the sidebar selection and accent bar: Appearance & editing, Sync, Privacy, Data & backups, Updates, Help & About. An update puts a dot on Updates. Below either dimension, use the whole window for the section list with current values. A detail replaces the list. Keep Back, the title and Close above the scroll area. Give each section its own scroll position. Don't nest a second scroll area inside Sync.

Setting descriptions wrap; stack controls below them when space runs out. Column and Inline set the app default (`hide_answers` means Inline). A choice in Page settings takes precedence for that page, its preview and its PDF. The example uses the engine, editor highlighting and the app default. Privacy explains which pages and folders the inactivity timer can lock.

In Data & backups, keep Export everything, Restore backup…, PDF settings and Reset app… distinct. Show the actual PDF folder. Restore replaces the local library; it isn't an additive import. After the file picker, the shared dialog shows the backup’s page count and explains what it will replace. “Restore and quit” is a danger button, with Cancel beside it. Sync is off on this computer when Omacus reopens.

F1 and Ctrl/Cmd+/ go straight to searchable Keyboard shortcuts. At narrow widths put descriptions below keys. Syntax examples and Tips & tricks share the Help & About section. Keep the installed version and an Updates link there; manual and automatic checks live in Updates.

### Desktop Updates

Reserve a spot between sync status and ⋯ in the notebook row. Only show the circled up arrow when there’s an action. Add a label when it fits, and keep the version and release notes in the tooltip and button name. Later returns to the page and quiets the shortcut for that version. Never open Settings or move the page when a check finishes.

The arrow, the Updates command in the switcher, and Help & About all open the same Updates section. Show the running version, the offered version, a published highlight and a link to the full notes. If the highlight can’t load, keep the link. Install update and Save and restart are separate choices. Package-managed copies open downloads instead. A failed save or restart returns to the editor with a retry in Updates.

### Popups and tooltips

One popup at a time. The autocomplete popup, a hover value, and a context menu do not stack. A hover card sits above the token it explains, and flips below if it would leave the window (`hover_tip_rect`). It never covers the token.

Style is `design::popup`: surface, border, radius 8, the shared shadow. Rows aim at 32px. The selected row is `selection`; hover on another row is `hover`.

Don't change the anchor math to restyle a popup. The editor measures the anchor. A screenshot fixture may pin one after that measurement, behind `OMACUS_SCREENSHOT_HELP`.

### Context menus

egui's menu, with the visuals from `design::apply`: radius 8, border, surface fill. Items are sentence case and stay in one line. Shortcuts sit on the right. Destructive items are last, after a separator.

### Dialogs

`design::dialog`: surface, border, radius 12, padding 20×16, the shared shadow, the shared scrim. Titles are 16px. Body is secondary text. Actions are a row: the primary or danger button, then quiet Cancel.

The page switcher and folder rename use the same frame with tighter padding. They are still dialogs.

In the web app a question opens high on the screen, under the bar, so the keyboard does not cover it. A scrim behind it dims the page and the pages drawer, under the bar, and takes the taps, so nothing behind the question can be pressed or typed in. A tap on the scrim does nothing: the answer is one of the two buttons, or Esc. The question sits above the drawer. Its buttons take the first tap while the drawer is open. The page switcher and the preview's Edit, Print, and Export PDF row also start under the bar.

Do: one question, two actions.
Don't: a third button that repeats Cancel, or a dialog wider than the sentence needs. 380px is enough for replace and handle. 340px is enough for delete.

### Web page decisions

Go to page (Ctrl/Cmd+J) searches titles, folders, handles and text. A result shows its location, handle and matching line, with the match in the accent. The selected result follows the arrow keys. Enter opens it. Shift+Enter previews it and Back returns to the result. The vault filter affects only the switcher. Concealed pages have no searchable body or handle.

Preview & share uses the page named in the bar, even from another page’s row. The document and sharing options sit side by side, or stack in one scroll on a phone. Back returns to the editor, row or search. Snapshot copies plain text with answers. Editable link previews only the text in the link. List linked pages separately, never in the printed page. A received link starts disconnected; review matching local pages before connecting or saving. Unsaved edits stay in the tab through reload.

A deleted preview offers Back, Restore and Delete forever… only. The question names the page and starts on Cancel. Resolve changes shows the affected page and both alternatives, with nearby lines for context. Keep both saves a separate page when there’s one unprotected line to decide. Decide later or Escape leaves changes pending and Review changes brings them back. A locked page shows neither copy’s contents.

Do: keep focus and shortcuts inside the decision. Keep the selected result in view and leave the editor’s selection alone.
Don’t: let the page underneath own a command, assume a matching handle means the same source, or resolve a conflict on dismissal.

Web Settings has its own full-height phone layout (see Web Settings below). The heading and Close stay on screen in every section.

### Desktop page review

Ctrl/Cmd+J keeps the high switcher. A result shows the page, its handle and location, and a matching line for a body hit. Keep protected text out of excerpts. Arrows reveal the selection, Enter opens it, Shift+Enter previews it, and Esc returns. Tab changes scope when there is a sync set. The displayed field doesn’t move the editor’s input-method focus.

Preview and Recently deleted temporarily use the whole window. A wide preview pairs the document with sharing choices; narrow windows stack them in one scroll. Back returns to the search or notebook without switching the open page. Plain text includes formulas and current answers. An editable link contains only the page text. Identify linked handles and ask before opening a link against local pages. Recovery has its own read-only list and detail, with Restore above and permanent removal separate. Cancel has initial focus for permanent removal and PDF replacement.

Review changes names the page, shows the alternatives and a changed answer when available, and separates selection from Save choice. Keep both is for one unambiguous change to an unprotected page. Decide later leaves the review available above the page. Never show a locked body or infer which device made an edit.

Do: keep the page ID attached to every action. Show focus with the accent ring.
Don’t: let the editor’s shortcuts act through a review, or save a choice on dismissal.

### Toasts

A surface card, border, radius 12, centered at the bottom. It rises above the on-screen keyboard (`--kb`, measured from the visual viewport), so Undo is never behind the keys. Only its button takes a tap. Whatever is under its words can still be pressed. It fades. Errors use `danger()`. Undo and "Open folder" are quiet text buttons in the accent. One toast. A new one replaces the old one.

### Banners

The web install banner, the shared-page banner and the rates note use `--app-accent-soft` (the accent at 14%) and the border token. One banner does not cover the first line of the page. Dismiss is a quiet control. The rates note says when cached exchange rates could not be refreshed. A short note in About says when this browser refused to keep saved pages, and points at Export.

### Web updates

Reserve one button in the notebook bar, including when Pages is closed. Only a waiting update or a new worker taking over shows the circled up arrow. Use the accent on its soft fill, with a tooltip and accessible name. Never open Settings, move the page title or push the notebook down when the arrow appears.

The arrow, Settings and Help & About lead to the same Updates section. Show the running version and a manual check. When ready, show Reload, Later and the offered version’s highlights. Only use the version and headings from that worker. Keep a link to the full notes even when the preview is unavailable. Later closes Settings and quiets the arrow.

Reload checks local saves, not delivery to another device. Ask before saving an edited shared page. Cancel or Esc keeps the draft. If a save fails or another edit arrives, keep the editor open and offer a retry in Updates.

### Saved pages when the app cannot start

If the web app cannot start, the loading line is replaced by the pages already in this browser. The note says the pages are still in this browser. Each page is a full-width row on the sidebar surface, with the border and the small radius. The open page is plain text under the list. Export everything saves a copy. A locked page is named Locked page and its words stay hidden. The panel uses the page background and the secondary text color. It only reads the saved pages.

Do: keep the page list and the export button on screen until the app itself is up.
Don't: clear the saved pages, or hide the list behind another spinner.

### Editor

The editor fills the sheet. Focusing it shows the caret, not a ring, a shadow, or a tap highlight. Otherwise the contenteditable's focus outline, including the one from the site stylesheet, becomes a rounded frame around the whole page on iPhone Safari. A screen-reader announcement stays in the page and is clipped so it is not drawn on the sheet.

On the web, the writing starts at the left inset. Its reading width stops at 832px, including the right-aligned answers. A faint accent wash connects the focused line to its answer. Inline keeps the answer after the expression. On a phone, a quiet equals sign marks the column result, including when it drops below its expression. Let long values wrap inside their own line, preferably between digit groups. Don't omit a sign, digit or unit, move the column to fit another line, or put layout characters on the clipboard.

Do: keep the accent focus ring on buttons, menus, sidebar rows, and fields. Keep `img.cm-widgetBuffer` inline, so a short line holds its answer beside the text.
Don't: outline the editor, or restyle the empty-page hint. It stays secondary text.

### Desktop notebook

The page name, its folder when there’s room, sync status and ⋯ share a single row level with the sidebar toggle. Reserve the status space even while it’s empty. Leave 12px between the vault picker, search and the compact page list. If the preferred sidebar would leave less than 420px for the notebook, show the 48px rail. Ctrl+B opens the list temporarily; returning to a wider window restores the preferred width and visibility.

Aligned answers end at a shared edge at most 832px from the start of the text. Keep the 24px left inset and 32px gap. Draw a quiet rule only on the active line when there’s room. Inline uses the available width and follows the expression instead.

Do: keep an answer with the last row of its formula. If it won’t fit, give it as many rows as it needs directly below. Copy the full result without inserting display line breaks.
Don’t: shorten an amount, resize the column while typing, or give a status change a second title row.

### Current line on a phone

With the on-screen keyboard up and the page focused, a row above the keys shows the line number and its answer. Previous and Next move to the ends of the neighboring lines. Tap the answer to copy it, or Done to return to reading. The row uses the sidebar surface, a hairline, 44px targets, and the editor face for the answer only. It takes space from the scroller, not from the text column. Long values wrap and can scroll inside the copy button. The install hint waits until the keyboard closes. Count the whole loss of visual height when detecting the keyboard, even when the browser has panned to a lower line.

Do: keep the caret in view, disable the arrows at the ends, and copy the complete answer even when the label is shortened.
Don't: offer a stale answer, cover the last line, or show the row while reading, searching, or using a hardware keyboard alone.

### Apple notebook

The notebook keeps one text view as the window changes size. On a narrow screen, Pages opens a list over the notebook. At 680pt and wider the list sits beside the page, with 240pt for On this device. Use Inter, the selection wash and the 3×16 accent bar. The first line names the page. Plus opens a blank page for typing. Don’t use the title as a page identifier.

Use the space the system leaves available. Keep the whole editor and its answers on one side of an active fold. On an open, flat screen there’s no seam. Don’t change the selection, undo history or keyboard focus to show the list when the window grows.

Set formulas and answers in 16pt JetBrains Mono with a shared right edge, up to 832pt from the start of the notebook. Allocate at least 44pt for each touch row. A wrapped answer gets extra space within its row. Tap the answer to copy it. While editing, keep the line number, Multiply, scrollable current answer and Done above the keyboard. Copy the displayed number and units without the equals sign. Never leave an old value available after typing.

### Android notebook

One native text field stays in place as the window changes size. Pages opens a local list on a phone. At 680dp the same pages sit beside the editor in a 240dp sidebar. Use the first line as a label, the selection wash and the 3×16 bar for the open page, and at least 48dp for touch actions. New page goes straight to typing.

Use JetBrains Mono at 16sp in the editor. Align answers to the first baseline of each expression, including wrapped lines. A long answer can shorten in that column; the scrollable Copy action above the keyboard shows the full value. Use Inter for controls, the accent for actions and results, and the danger color with words for a failed save.

If a calculation runs out of time, show “Timed out” in the dim text color in its answer column. Give the current line an accessible hint to try a smaller calculation. Don’t offer Copy for a timeout or move the keyboard.

Do: keep the active page, selection and keyboard focus through a resize. Copy the current line’s complete display string, including units.
Don’t: keep an old answer available during an edit, identify a page by its title, or open a blank page over an unreadable file.

### Android Sync

Put Sync below the page list. Group Shared and On this device separately in both the phone picker and the wide sidebar. Once linked, show the location below the title in the same 48dp bar. Tap the heading for status and Sync now. Keep “Pending” distinct from “Exchanged”: an exchange does not confirm receipt on another device.

Use one scrolling panel with a single primary action. Show the six digits and four words until both devices agree. Show a preview of each local page with an empty checkbox and explain that the originals stay local. Never offer Quick calculation. Wait for the protected notebook before showing an editor, even on a Quick launch. Ask before opening local pages if the last shared page is unavailable.

### Apple Sync

Keep Sync at the foot of Pages. Group Shared and On this device separately. Use the page name and a quieter location in one 44pt bar. Tap the status for details and a foreground exchange. A saved draft, a pending change and a server exchange are different. Don’t claim delivery.

Keep the Privacy policy link below Sync, outside the scrolling page list. Label the whole row and indicate that it opens the browser. Don’t require joining a notebook to read the policy.

Open directly on the saved page and selection. Show progress until the notebook is known. If the shared copy is unavailable, offer Try again or Open local pages. If the saved page is missing, ask before opening local pages. Don’t show an editable local page and then switch it under someone’s hands.

Use a scrolling sheet with one primary action. Compare digits and words on both devices before offering local pages to copy. Show the start of each page, leave every box empty and say where the originals stay. Don’t offer Quick calculation. Keep the page, caret and fresh answer in place during unrelated updates.

### Quick calculation widget

The small Apple widget is a single shortcut. Use the Omacus icon, accent compose symbol and “Quick calculation” in display type on the app background. Let the system set the margins and corners. Don’t show a page name, formula or answer, even in the gallery.

The Android widget uses the same shortcut in a 2×2 Home screen tile. Use the app background, icon, accent compose symbol and a single label that fits the launcher’s grid. Keep the preview identical. Don’t put page names, expressions or results in the widget or its action.

Open a fresh line on the same local Quick calculation page with the keyboard ready. Reuse an empty last line. Back returns to the previous page and caret. Keep Pages available and don’t replace a note with a matching first line.

### Empty states

An empty page shows `empty_sheet_hint`: where pages are, and Ctrl+B / Ctrl+J. Secondary text, wrapped, left aligned with the editor. Don't add an illustration, and don't say "sheet".

### Settings

Grouped cards on the surface color, with a caption above each group: Appearance, Answers, Lock, Export, Updates. Each row is a label, a description, and a control aligned to the right. The path of `settings.toml` is a caption under the groups.

Lock is the "Lock again after" combo (1, 5, 15, 30, or 60 minutes, or Never). Desktop keeps the folder picker, Omarchy, Custom, and update checks. Export everything is a quiet button in the Export group. It writes one file of pages, folders, settings, and Recently deleted. Locked pages stay locked in that file. The lock dialog uses the shared dialog frame. Choosing Lock on a page with no password asks for a password and a confirmation, tells you to save it in a password manager, then locks the page. Remove lock asks for the current password and stores the page without one. A wrong password leaves the page as it was. "Remove lock" is a danger button. Unlock, Lock, and Change stay primary.

### Web Settings

At 800×470 and up, keep a fixed rail with Appearance & editing, Sync, Privacy, Data & backups, Updates and Help & About. Give the selected row the selection fill and an accent bar. Up and Down change sections. At smaller widths **or** heights, use one full-height index with current values, then a detail screen with Back. Escape goes back from a compact detail or closes Settings. Close returns to the opener. Keep the heading and controls inside the safe areas and the visual viewport above the keyboard.

Do: scroll the detail pane, including the list of synced devices and the actions after it. Keep the header and rail in place. Open direct links in the requested section.
Don't: nest another scrollable list in a panel or put controls under the notebook bar.

Use a segmented radio pair for Column and Inline. The sample shows the app default even if the open page has its own layout. A choice in Page settings overrides the default on this device for that page, its preview and its PDF. Start typing when a page opens is local to this device; by default touch screens open to read, other devices to edit. A new page always takes the caret.

Privacy shows the idle timer for password-protected pages and folders, not an app lock: 1, 5 (default), 15, 30 or 60 minutes, or Never. Keep the password warning alongside the timer.

Data & backups separates Export everything (pages, folders, settings and Recently deleted, with locks intact) from additive Import pages and the confirmed Reset app action. Don’t promise a desktop restore. Help & About groups searchable keyboard shortcuts, syntax and tips above About. Keep install options there, separate from Updates. Show build hashes there in wrapping monospace caption text; an unpublished copy says Not a published build.

### About

On desktop, the wordmark and version, "Math, the way you write it.", an Updates link and a "Private by design" card. That card says pages stay on this computer, and that with sync on a sealed copy can leave. The server cannot read it. In the web app, About says pages stay in this browser, on this device, and with sync on a sealed copy can go to other phones and computers. A share link carries the page after the #, export a copy from Settings, and on iPhone and iPad add Omacus to the Home Screen so Safari keeps them. If the browser refused to keep saved pages, a line there says so and points at Export. Links are accent, frame-less: Website, Docs, What's new, Privacy, Report an issue, Source code. The license line is muted.

Don't add metrics, testimonials, or a changelog inside About. "What's new" opens the updates page.

### Updates

`omacus.com/updates` is a timeline of releases, newest first. A version is a pill (`--radius-pill`) in the accent. The date is caption size. The headline is the release's title, a bold line at the top of the notes, and the sentences under it are the body. A release marked minor or internal folds into a disclosure under the newer entry. Screenshots sit in the notes, with `--radius` and `--shadow-md`. A Details link points at the full change list.

Do: use the marketing tokens (`--bg`, `--text`, `--line`, `--accent`). Follow the 4px spacing scale. Body copy under a release uses `--prose-gap`. Keep one accent.
Don't: point the page at `--app-*`, or put a hex color in `site.css`. Light mode only reassigns tokens in `tokens.css`.

### Story

`omacus.com/story` is a third-person account of why Omacus exists and how it is built. Ajith and Avinash are named when the sentence is about both of them. Avinash is the name when the sentence is about one founder. There are no profile links. The counts and the timeline are filled in when the site is built (`site/tools/story.py`), from the repository and the release list. A figure that cannot be counted is left off. Sync is in the published web app. Turn on sync is in the sidebar.

The page uses the same marketing frame as the sync page: a kicker, a serif word in the title, version pills, the timeline, and the on-this-page rail. It stays on the near-black marketing palette. The column is 780px. The title uses the sync page's size. A section heading is 30px, with 48px above it and `--space-2` below. Paragraphs on this page use `--space-2`. The homepage's 120px section padding does not apply.

Do: use the marketing tokens. Follow the 4px spacing scale and the radius scale. Keep one accent. Write in the third person, plain and short.
Don't: hardcode a count or a date in the page, point the page at `--app-*`, put a hex color in `site.css`, or link a founder's name to another site.

### Site header

Features, Docs, Sync, and Story stay in the bar. Use cases, Guides, and Updates sit under Learn. GitHub is an icon, and its name is GitHub. Open app and Download are separate buttons. On a phone the menu leads with Open the web app, then Download, then the same links. Learn is a group there, not a second bar.

Do: use the marketing tokens. The Learn menu uses the panel, the line, and the medium radius.
Don't: put the web app and the download on one button.

### Trying a calculation on the website

Three quiet links below the web app lead straight to the project quote, event budget and monthly budget on the examples page. Each calculation is text, with each answer beside its line. The link in the title bar opens those same lines in the web app. Its accessible name includes the example title. On narrow screens, drop the decorative dots before squeezing the title. At the end of a guide, Open the web app and All downloads go directly to their destinations.

Do: keep the answers and links readable without JavaScript. Use the marketing accent for links, with `--hit` as the minimum height and `--space-3` more on touch screens.
Don't: hide the calculation behind a preview, include private numbers in a link, or imply a shared example is already saved.

### Sync page

`omacus.com/sync` and the band on the homepage. The page explains how sync works now: pages are encrypted on the device, the server cannot read them, 12 recovery words, linking a phone with a code, offline edits, and a nightly sealed copy kept for about 30 days. It says what the server can see (that a sealed copy exists, its size, when it was saved, how many phones are linked, and the sealed bytes) and what it cannot see (page text, page names, recovery words, and keys). A video stays off the page until there is one to play. The Turn on sync button in the sidebar explains sync, then sets it up in that window. This version syncs one named set of pages. The page does not offer a form, a sign-up, or a waitlist. The words shown on the page are an example, labeled as one. The page has its own share image, `site/img/og-sync.png`.

Do: use the marketing tokens. One accent. Say the recovery phrase is 12 words. Paragraphs on the sync page and in this band use `--prose-gap`. Don't give them a margin of their own. When a video is added, the slot uses the raised surface, the line, and the medium radius.
Don't: collect an email, call the phrase 24 words, or say sync is coming soon. Don't show an empty video slot, and don't embed a third-party player until there is a video. The launch video may show sync as a feature.

### Desktop sync

The vault picker, notebook status and Settings all open the same Sync section. Use the Settings card, title and body tokens. The fixed Back control and Esc return from a step before leaving Sync. One pane scrolls, including the actions below Devices. A keyboard focus ring stays inside the pane.

- **Sync is off.** Explain encryption and local files first. Three equal choices: start with an invitation, join with a linked device’s one-time code, or use 12 recovery words. Keep the chosen route through key setup. Require the saved-words switch and three-word check. Print… warns about the default printer and asks first.
- **Pages already on this computer.** Show the count and ask whether to include unlocked files or keep them local. Don’t assume a join means uploading existing pages. Back returns to the pairing check or recovery form.
- **A locked page.** "Harbor notes is locked." "This page is locked with a password on this computer. That password is not a sync key. Unlock it to bring it into sync, or leave it here. The password never leaves this computer." Unlock. Leave it here.
- **The same name.** Ask only about a local file and a different synced page. Show the first line that Keep both will write to the local file. Never pick between two remote files.
- **Device waiting.** No dialog. The sidebar captions are My pages and On this computer. A row says Device waiting. The top bar chip says the same, with the defined-color dot. Scratch sits under On this computer.
- **Pairing.** The desktop can show a QR code to a phone and accept a typed code. No pretend camera. Show the six digits and four words on both sides before approval. Keep Cancel visible while waiting and offer a new code when the old one expires.
- **Set up your keyring.** Shown before setup continues, when the key store on this Linux computer is not unlocked. "The key store on this computer is not unlocked. Set it up once. After that, Omacus does not ask for a password when this app opens." "This leaves the key store without a password. Omacus can open it again without asking. A password on the key store asks again every time." Set up the key store. Use a passphrase instead. ← Back returns to how sync works. The window says "Setting up the key store…" while that step runs, and it stops waiting after a few seconds.
- **Sync couldn't open its key.** Shown when sync was on here and the saved key did not open, for example after the key store refused it. "Sync is still set up on this computer, and your pages are here. Omacus could not read the sync key from the key store this time." The reason is in red below. Try again. Not now. The sidebar still says Sync, and Sync opens this screen with the reason until the key opens. It never offers setup, which would replace the saved key.
- **Choose a passphrase.** Shown only after Use a passphrase instead. "This computer keeps the sync key in a file locked with a passphrase. You type it when sync starts here. Omacus does not keep the passphrase." Passphrase. Type it again. The hint says at least 8 characters. Continue. A short passphrase says "Use at least 8 characters." A mismatch says "Type the same passphrase again." ← Back returns to how sync works.
- **Enter the passphrase.** Shown when sync starts and the key file is locked. "Type the passphrase to open sync on this computer." Passphrase. Open sync. A miss says "That passphrase didn't work. Try again." Not now closes the dialog. Turn on sync opens it again.

When sync is on, the vault picker offers the synced set, On this device, and All pages. All pages groups both lists; a selected vault shows only its own pages. Sync settings are in the picker. The page menu offers Move to My pages or Move to this computer. Moving asks first. Undo puts the page back. The chip says Live while the connection is up, Syncing only after about a second, Offline when it is not, Sync paused, or Not saved in the danger color. It stays quiet before setup, during the invite words and the word check, and after turn off. A removed computer still says Sync paused.

The device key stays in the system key store. Linux uses Secret Service when the default or login collection is unlocked. If the key store is running but nothing is unlocked, Set up the key store creates a login collection with no password and checks through Secret Service that it is unlocked. It does not open a password prompt. The next time Omacus opens, it asks Secret Service to unlock that collection. A collection with no password opens, and there is no prompt. A collection that already has a password is left alone, because a passwordless sign-in cannot unlock it, and it would ask again every time. Use a passphrase instead is the only way to the passphrase file. That file is created mode 0600 and replaced as a whole, so a crash leaves the previous key. The passphrase is typed when sync starts, and it is not stored. A slow key store stops after a few seconds instead of freezing the window. Windows uses DPAPI for this user, with no prompt, and the file next to the library is that ciphertext. Mac uses the Keychain for this device only, not iCloud. A plain key file is removed if one is found.

**Sync status.** The named set shows linked and local counts. Keep “Saved here” separate from the last confirmed server exchange this session. Live is a connection, not proof of delivery or full recovery. Give offline and incomplete recovery states an explanation and next action. Put Sync now (Try again after a connection failure) and Add a phone or computer… before Devices.

**Devices.** Label this computer first. Show each linked device’s name and last open when known. In narrow windows, stack actions below names. Do: key each row by device identity, name the device at confirmation, and explain which copies stay readable. Don’t: offer Remove on this computer. Turn sync off on this computer… is separate, below the list.

The setup cards wrap their two lines of text between the icon tile and the chevron, and the card grows to fit. The words to pick on the check screen wrap as a row.

The web app's Sync card has the same list and the same two quiet links. It says "this phone" on a phone and "this computer" anywhere else. That goes by the device, not by the width of the window: a narrow browser window on a computer is still a computer. The sidebar footer has a stroked gear and the word Settings; sync is in the vault picker and About is in Settings.

### Sync test

Invite-only, labeled `1.0.0`. The desktop app shows Turn on sync in the sidebar. That explanation sets sync up in the desktop window, and the window seals pages before they leave. `relay/www` is the small test page. The same screens also live in the web app's Settings, on a Sync tab, including the published app. When sync has never been set up, Turn on sync is in the sidebar, and on a wide window it is also in the top bar. It opens a short explanation: pages are encrypted before they leave, the server cannot read them, 12 recovery words, and linking a phone. Set up sync then opens the existing first screen. A narrow phone keeps those words in the pages list and leaves the top bar for the page title. The top bar does not say Sync paused before setup. The invite, the recovery words, and the word check do not say Sync paused either, even when sync was paused on this phone before. Turn sync off leaves the top bar quiet. A phone that was removed still says Sync paused. `data-sync-test="1"` on the page keeps that copy's pages separate. One question or one instruction on each screen. One primary button. Secondary actions are quiet text links. A small ← Back link sits on the left. On the choice screen it follows the cards. On a numbered step the progress bar is above it. The first-device flow shows a four-step progress bar. On a phone, every sync screen is a bottom sheet and the editor stays dimmed behind it. The typed code is the main way to join. Scanning is a shortcut. Each step says what to do on the other phone or computer. Starting a new set of pages asks for an invite code. Joining, and opening pages with the recovery words, do not. The 12 words are called recovery words everywhere on these screens.

Before, the first screen offered three peer actions, and later screens talked about "devices" without saying which phone was doing what.

- **Sync.** "Pages can open on your other devices. They stay on your devices. This test cannot read them." Turn on sync. Add this device. Use your recovery key.
- **Turn on sync.** Step 1 of 3. "Next you will get 12 words." Turn on sync. Not now.
- **Save your recovery key.** Step 2 of 3. Twelve words and a picture. "Write them down, or print the sheet." Copy. Print. I saved them.
- **Pick the three words.** Step 3 of 3. "From your sheet, pick word 3, word 7, and word 11." Confirm. Back.
- **Sync is on.** "This device" and "Linked device", each with Remove. Add a device. Back. No success screen, and no way to turn sync off.
- **Add a device.** A picture first, then a short code. "On the new device, scan this code or type it."
- **Add this device.** Scan code. Type code. Back. A miss could say the server had no pages.
- **Type the code.** A field. "It looks like K7QM-4R2P-9HNX." Continue. Back.
- **Scan code.** "Point the camera at the code." Type code instead.
- **Add this device, waiting.** The six numbers. "Tap Approve." Cancel.
- **Approve a new device?** "New device wants to open your pages." Approve. Not now.
- **Use your recovery key.** One box. Scan recovery sheet. Open my pages.

After, the words name a phone or computer, and each screen is one step.

- **How sync works.** The direct entry explains encryption, offline edits and page choice. Set up sync names the invitation and the 12 recovery words up front. Join with a code or recover with words from here too. Not now closes Settings.
- **Turn on sync.** Three equal choices: start a set with an invite, join one with a code from another device, or recover with 12 words. Don't ask for a name until a path is chosen. Before including existing pages, give their count, explain the local option, and warn on join and recovery that a matching page can leave sync on both devices.
- **Start fresh on this computer.** Step 1 of 4. The progress bar, then ← Back. "Your pages get encrypted here before they leave. The server stores them but can't read them." The name field is filled in with a guess. A browser fills in its own name, such as Chrome on Linux, Safari on Mac, Firefox on Linux, Edge on Windows, or iPhone. The desktop app fills in Omacus on Linux or Omacus on Mac when the browser string says omacus-desktop. The person can change the name. The hint says "Shown on your other devices so you can tell them apart." Then "Invite code". The field is a normal left-aligned line, placeholder "Code you were given". Distinguish an invite from a join code and ask for a private place to save the words. Continue. A wrong or used code says "That invite code didn't work. Check it and try again." On a phone the heading says "Start fresh on this phone." This screen is only on the first-device path.
- **Save your recovery words.** Step 2 of 4. The progress bar, then ← Back. "These 12 words are the only way back in if you lose every device. Omacus never keeps a copy, and you won't see them again." The twelve words are a 3 by 4 grid, full width, on a computer and on a phone. The grid is named Recovery words. There is no picture on this screen. "I wrote these down or printed them somewhere safe." is the same switch as a setting (`design::toggle`). I saved them is the primary button, and it stays quiet until the switch is on. Print and Copy are links. Warn about shared printers and clipboard history. Print is the twelve words, with no picture. ← Back does not turn sync on. This check happens once, at the start.
- **Do these match your paper?** Step 3 of 4. "Pick word 3, word 7, and word 11." Six choices each, nothing to type. The word that is picked uses the primary button; the others stay quiet. Each choice is its own control, so the word that was tapped is the one that stays marked. These match. ← Back returns to the words. A miss says "That's not word 7. Look at your paper and try again."
- **✓ Sync is on.** Step 4 of 4 uses the same status, actions and device list as home. Done leaves the setup progress bar behind.
- **Sync is on, home.** One scrolling Settings pane under the fixed header. Last save here refers to a successful write of the current page in this session. Last server exchange needs a completed sync checkpoint or a successful check of an unchanged copy. Neither time means another device has read an edit. Show the open page’s location, a waiting or offline message when needed, and Sync now and Add a phone or computer above the whole list. Do not replace a refusal to read the copy with an assertion that this device was removed.
- **Linked devices.** Put this device first, marked with the green dot and “ · this computer” or “ · this phone”. Rename applies across devices. Only other rows have Remove. Confirm against the chosen device by name and ID. Explain that saved pages remain readable there; Keep it returns to that row. Keep the set name and marker, the local page explanation and a separate This device section with Turn sync off in the same scroll. List changed stays until Got it. This notice never stops a save.
- **Sync is paused.** "This computer is not on the list, so new pages stay here. Your pages are still here. Join again adds this computer back. Nothing already here is deleted." Join again. Check again. Check again asks the server once more. It does not add a device and it does not delete pages. The top bar says Sync paused. There is no device list, no Remove, and no extra step to turn sync off. Sync stays at the bottom of the sidebar, and tapping Sync paused opens this screen. Every other status can be tapped too. It says what it means, and it opens Sync when Sync is closed. It does not leave a sync screen that is already open. List changed still opens the list sheet. A missed read is not this screen. It says "This computer could not read the saved copy. Your pages are still here." When that reply came from the server, the status says Couldn't read, not Not saved. Not saved is only when the request got no reply. A wrong clock says Check the time, and the sentence says to set the time. A computer that is still on its own list leaves this screen and sends again. Turning sync off shows the server's sentence when the server answered. Just turn off here keeps every page on this computer and stops syncing here. The recovery words still open those pages.
- **An approval that cannot be opened.** The screen names the check. "The approval's list didn't check out." "The saved copy's list didn't check out." "The approval's list version doesn't line up." "The saved copy's list version doesn't line up." A phone that is already on the list says so. A phone that is no longer on the list says so.
- **Add a phone or computer.** "On the other phone or computer, open Sync and choose My pages already sync on another device. Type this code. It works for about 5 minutes, and only once." The code `K7QM-4R2P-9HNX` comes first, in the same centered mono style as the join field. Explain that numbers come first, then words. "Or scan this picture." When the code expires, replace it and the picture with Get a new code. ← Back. While that code is still good, this phone checks for a join about every 2 seconds, including when this tab is not the one asking the server on the slow poll. A hidden tab waits about 3 seconds. A busy answer waits 4 seconds, then 8.
- **Join your synced pages.** ← Back, then the heading. "On a device that already syncs, open Sync → Add a phone or computer. Scan the QR code it shows, or type the code." The join code is labeled "Join code". The field is large, centered, and mono, with the placeholder `K7QM-4R2P-9HNX`. A square Scan QR code button sits on its right and opens the camera. A scanned join code is sent the same way as a typed one. The hint says "12 characters · or tap the scan button to scan the QR code." The code is twelve letters, in three groups. A dashed row says "Lost your other devices?" and "Use recovery words →", which opens Use your recovery words. Then the name field, filled in with the same kind of guess, and it can be changed before Join. Join. After confirming the match, choose what to do with pages already on this device. Nothing sits under Join. The phone that is joining checks for Yes about every 2 seconds. A bad code says "That code didn't work. Check it on the other phone or computer." That message sits next to the join code, and the field points at it. The join path never says there are no pages.
- **Scan the code.** "Point the camera at the picture on your other phone or computer." Type the code instead.
- **Approve on your other device.** First compare six numbers. Keep Cancel available while waiting and let someone enter a new code if the wait fails.
- **Do these match?** "The same six numbers and the same four words should be on your other phone or computer." The six numbers, then the four words. These match. Cancel. Yes stores this phone on the list before the pages open. The pages open only after These match. If this phone stops waiting, the same code works again. If it never finishes after Yes, that row is removed and the same code works again. A code that was already used, or that has expired, still does not work.
- **Is this Harbor phone?** Name the requester and the set it wants to open. Compare numbers first. Keep Yes, approve it and No together. Only after approval can the joining device show the four words. Keep the same numbers and words available on the approving device for comparison. A request that expires leaves the screen; when Settings is closed a pending request shows as Device waiting.
- **Use your recovery words.** A name for this phone or computer, then a Recovery words label on the box. Explain how to enter the 12 words and point to Recently deleted for restoring a deleted page. Open my pages. ← Back. There is no scan on this screen. Open my pages adds this phone or computer to the list and goes to the home screen. That row is marked, and it has no Remove. The other phones and computers see it once that copy is saved. There is no second word check. Typing the 12 words is the check. A problem on this screen sits next to the recovery words, and the field points at it. An invite code that is missing or refused sits next to that field the same way. A computer that is not on the list does not say sync is on.
- **Turn sync off on this phone?** Name this device and set. Explain what stays here and which devices keep syncing. Keep the recovery reminder. Turn sync off. Not now. Turn sync off stores that shorter list, then forgets the key on this phone. The pages stay. The top bar says nothing about sync, and Turn on sync is offered again. If sync cannot be reached, this phone says so. Try again. Just turn off here leaves it on the list, and another phone or computer can still remove it. The top bar stays quiet on that path too.

Tab stays inside the Settings dialog. Back and Escape return one task at a time when it is safe to leave the step. Compact layouts use the Settings header's Back button instead of a second one in the pane. Closing Settings returns to the opener. On partial recovery, say so even when connected. Explain what might be missing and suggest opening another linked device that has the pages and checking again. A later server exchange alone does not prove that recovery was complete.

The home screen is one named set of pages, plus the pages that stay on this phone or computer. The name of the set and the names of the phones live inside the sealed pages. The vault picker uses that name for the synced vault. In All pages, it is also a caption above the synced pages, followed by On this device for local pages. The caption, then the pages, then the pages in a folder, each sit one step to the right. Chevrons on one level line up, and a page name lines up with a folder name. Each caption collapses. A page moves by dragging it from one caption to the other. Ctrl-click or Shift-click selects many, and the page menu has Select and Move to… for a touch screen or the keyboard. Move to… lists the set and On this phone or On this computer, so another set can be added on this same screen later (planned for v1.1). This version has one set. This phone keeps a list of sets. Each entry has its own device file, revision, last synced pages, paused flag, and name. This version opens one entry. The account id and the sealed marker stay as they are. Moving asks first. Out of the set: the page stays on this phone, other phones take it out of the set, the copy already there stays and will not get later changes, and nothing is deleted. Into the set: other phones get this copy, and a page they already have stays one page. Undo puts the pages back. Moving keeps the same page.

When sync has never been set up, the top bar does not say Sync paused. The invite, the recovery words, and the word check stay quiet too, even when sync was paused before. Turn sync off leaves the top bar quiet, and Turn on sync is offered again. A phone that was removed still says Sync paused. Turn on sync is the entry, in the sidebar and, on a wide window, in the top bar. After sync is on, the status sizes to its words. A cloud shows the state: a check when these pages are live, the cloud alone while a save is still going, a slash when this phone is offline, and a pause after this phone or computer is removed. Not saved is the error, in the danger color, and tapping the status opens Sync. When the list of phones and computers changes, the status says List changed until Got it. Tapping List changed opens the sheet described above. After sync is on, Sync in the sidebar opens this home screen, and the collapsed rail's cloud does the same. When a phone or computer is waiting to join and Sync is closed, the approve screen opens on its own, and the status says Device waiting, in the top bar and in the sidebar. That word stays readable on a narrow phone. Tapping it opens Sync on the approve screen. It goes away when that phone is approved, or when the request expires or goes stale. The same cue is there for a wide window, a phone, and the desktop app's browser string. The desktop window seals pages in this window, and the same cue sits in its top bar and sidebar. Live stays while the connection is up. Syncing replaces it only after about a second of work that is still waiting, then Live comes back, and the two do not take turns. Offline means this device is not connected, and the edits are saved here. On a narrow phone the word hides and the cloud remains, with the full status as the button's name. A deleted line stays deleted. A line typed on the other phone at the same time stays. A save uploads the pages that changed. A line typed while that save is still going out is sent too. Only one open tab asks to approve a phone or computer, or to remove one. A request with no signature, a repeated request, or a request from a removed phone is refused. An older sealed copy is refused, and the phone says "That copy is older than the one already on this phone." The sidebar version line reads `omacus 1.0.0`. On a narrow phone the version label in the top bar is hidden, so the page title keeps the room. The closed page list casts no shadow and leaves no line along the left edge of the page. When On this computer has no pages, a line under that caption says they stay on this computer. Rename shows the word Name, then Save and Cancel. The approval screen names the phone or computer that asked. The six numbers stay on the approve screen and the join screen, where both sides compare them, and they are not repeated on each row. Remove uses that phone's name. When the name is still Phone or computer, the heading is Remove this phone or computer? Not saved on the Sync tab includes the server's message. It does not include a code that failed on the phone that is joining.

The admin page lives at `/admin` on the sync host. It mints an invite code, lists the codes, pauses new signups, sets the account, storage, device, and rate limits, and removes a sealed copy after the account id is typed again. It shows the last nightly copy, the status of each account, and any copy that did not save. Restore asks first, then writes one account or every account from a chosen day. Stats show how many accounts and phones or computers are stored, the total size, how many accounts were used in the last day and the last week, how many accounts were created in the last week, and the last nightly copy: when it ran, whether it saved, and its size. Each account shows when it was created, when it was last used, when its sealed copy last changed, its size, how many phones and computers are linked, and how many times it was used in the last day. A time reads as how long ago it was, and hovering shows the exact time. The device count is the phones and computers on that account's list. It does not show page text or names, and it cannot open a page. A missing or expired Access sign-in says "Sign in again." A wrong admin key says "That key didn't work." Create code is the one primary button. Pause, Resume, Save limits, and Copy now are quiet. Remove sealed copy and Restore sealed copy are danger text. Cancel on the restore confirm is quiet. The code is shown once.

The test copy keeps its own pages, separate from the published app. Offline, the pages already on the phone stay there. The server still never sees the words or the pages.

Do: use the app tokens. Sentence case. One primary button on each screen. Trip Budget for a made-up page.
Don't: put the test label on the website, hide the Sync tab in the published app, write the words anywhere but the phone, name the parts of a key in the words a person reads, or show page text or names on the admin page.

### Native app preview

Show the real widget and editor together on the homepage. Keep the shortcut smaller than the page, preserve the app colors and repeat the calculation as text. Use the marketing palette for the caption. The browser example is separate from these native previews.

Link to `/download/#mobile` for availability. Keep the web app first and desktop downloads separate. Replace the iPhone and iPad status paragraph in `fill_downloads` with a link only when a public TestFlight invitation is active, then regenerate the page and update the preview copy.

### Foldable showcase

Under "Nothing to install" the homepage shows one small unfolded phone, about 440px wide and centered, with a one-line caption. It is not its own headline. Unfolded, the device lies flat, landscape, about 4:3. The rim is polished stainless (`--metal-hi` through `--metal-edge` in `tokens.css`), with a thin black bezel, large corner radii, two small buttons on the right edge, and a soft shadow. A status strip sits above the app on both halves: the punch-hole camera and the time live in that strip on the right, clear of the app's own bar. The halves meet at a barely-there crease: one pixel of highlight and one pixel of shadow, each at 8% opacity. The black bezel stops at the outer edges, so the crease is not a bar through the note. The soft shadow belongs to the whole phone; each half does not cast one, or it would fall across the page. Inside, the page list is the slim sidebar and Trip Budget fills the rest, so the note continues across the crease. The picture is the dark app, rendered near 720px wide, with the page list about 30% of that width, so the type stays proportional and the page names fit. A line does not wrap. The marketing page itself stays near-black.

Do: use the metal tokens for the rim and the buttons, and the marketing tokens for the crease, the time, and the caption. The caption uses `--type-caption`, `--faint`, and `--prose-gap`. The picture has width, height, lazy loading, and alt text that names the page and the two panes. Corners and padding stay on the radius and 4px scales.

Don't: give it a kicker or a serif headline, name a phone brand, say "PWA", or point the type at `--app-*`. The screen fill behind the picture may use `--app-bg`, because that fill is the app. Don't reuse the `.shot` crop. Don't put a hex color in `site.css`. Don't ship a second, light screenshot.

### Preview and PDF typography

The preview is a document: title at 16px, body in the proportional face, answers in brackets in the accent (or `--print-accent` / `ANSWER_INK` when printed). Back or Edit is quiet and Copy is the primary action. Print and Export PDF are quiet buttons. "Delete forever" on a trashed page is danger text, not a filled button, so Restore stays the one primary action.

A fenced code block in the on-screen preview uses the hover fill, the border token, an 8px radius, and the monospace face, with 8px of side padding and 6px above and below. A long line wraps. Print and PDF use the paper fill and Courier, above, not the screen accent.

Don't restyle the PDF operators to follow the screen theme. A printed page is black, gray, and a dark blue that still reads when the printer is grayscale.

## Accessibility

- Text that someone must read meets WCAG AA against its background: 4.5:1 at body size. The theme tests lock the built-ins. A new theme file should be checked the same way before it ships as a default.
- Focus on a control is an accent ring, 1.5px, from `design::apply` (`widgets.active.bg_stroke`) and from `design::field`. Buttons, menus, sidebar rows, and fields keep it. The editor surface does not: the caret is the indicator, and a ring there frames the whole page. Don't remove the ring from a control, and don't rely on color alone for the open page — the accent bar is there too.
- Every action that a pointer can do has a key. Esc closes the frontmost dialog or popup. The editor keeps its own keys (Ctrl+J, Ctrl+B, Ctrl+\, Ctrl+,).
- Hit targets are at least 32×32, except the compact desktop page rows and sidebar top bar, which are 28px tall. On a touch screen (`pointer: coarse`) the web app raises `--hit` to 44: sidebar rows, menu rows, the footer rows, and text links are 44px, buttons are 40px, and a field is 16px so iOS does not zoom when it takes focus. That goes by the pointer, not the width, so an unfolded phone in the wide layout gets it too. A small close button keeps its 32px look and takes a 44px press. Where nothing can hover, a row goes back to rest when the finger lifts, and the press itself shows on the row.
- Don't convey state with color alone. A switch moves its knob. A selected row is filled. An error has words.
- Honor `prefers-reduced-motion` on the web. The desktop app has nothing to reduce.

## When you add a component

1. Read this guide.
2. Use `theme` and `design` on desktop, or the custom properties on the web. No new hex.
3. Add a short do / don't under Components, in the same change.
4. Attach before and after screenshots to the pull request. Light and dark, if both change. Desktop and web, if both change. Use made-up pages (Trip Budget, Groceries, `@trip.total`). Never a real customer's names or figures.

`OMACUS_SCREENSHOT=out.png` saves the window after a few frames. `OMACUS_SCREENSHOT_HELP` opens one of `settings`, `about`, `replace`, `switcher`, `preview`, `rename`, `renamed`, `update`, `picker`, or `hover`.

### Find in page

Ctrl/Cmd+F or Find in page in the page menu opens a compact bar above the editor without expanding the sidebar. Search is literal and case-insensitive, with highlighted matches, a current/total count, previous and next buttons, and Close. Enter advances, Shift+Enter goes back, and both wrap. Escape closes the bar and returns focus to the page. An empty query has no highlights; a failed query says No matches. The sidebar field continues to filter page names independently. Use existing field, spacing, selection, and accent tokens; keep touch inputs at 16px.

On desktop, Find uses the empty part of the page menu row so opening it leaves the writing in place. In a narrow window the controls wrap below the row. Reopening Find selects the previous query. The current match has the selection fill and an accent underline. Edit match (Ctrl/Cmd+Enter) closes Find and selects that text in the page; Esc leaves the original caret alone.

Do: give the field and controls 32px targets and keep the arrows in place as the count changes.
Don't: obscure the words with the highlight, shift the menu button, or show a value card while the page scrolls.
