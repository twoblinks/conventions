---
name: ui-design
description: Build, change or review an interactive user interface - a web page or app, a desktop window, a plugin's panel, a terminal UI's screens - for layout, states, wording, links, keyboard, phones and narrow windows, and checking it on screen. What a command prints - skill `cli-output`; pictures and animations - skill `visual-design`.
---

# User interfaces

## Start small and consistent

- For a new screen, show rendered previews (and each option) before
  building it.
- Use the stack, components and theme of the project's other
  interfaces. Share a component instead of copying it. Every app has the
  theme's colours and a favicon.
- Show little by default: a short status and the action most likely
  needed. Details go behind a collapsible part, an info icon or a link to
  the full page. Collapse finished items into a count.
- Put a status where the person already looks.
- Show the same state the same way in every view: the same colour,
  pattern, words and detail. A badge and its detail view agree.
- One name per thing, in labels, tooltips and docs. Avoid a name that
  already means something else nearby (a "job" that is not a CI job).
- Few lines and frames: show what belongs together by a shared
  background or edge.
- One spacing scale. Line up related controls; controls in one row have
  the same height. Right-align numbers that people compare.
- Colours come from the theme's variables, in light and dark mode.
  Warning colours only for states that need action.
- The web and desktop versions offer the same features. Controls of one
  kind live in one standard place.
- A dashboard fits one desktop screen.

## States

What the screen shows must be true, in every case.

- What can be clicked looks clickable and reacts to hover; pressed and
  selected look different from hover. Nothing else reacts to hover.
- A disabled control looks disabled and says why.
- An error appears next to its control, one message per cause, says
  what happened and what to do next, and goes away once fixed or reset.
  Invalid input never runs the action.
- Confirm an action that shows no result ("Copied"). Copied text is the
  text shown.
- Offer an action only where it can help, next to the item it acts on,
  and its reverse too: Log out next to Log in.
- Update a status when it changes, not only on reload, and never let it
  stay stuck ("Logging in…" forever).
- Keep list order stable: do not sort by a state that changes often.
- Nothing jumps: progress bars, notifications and new content do not
  move or cover the controls.
- Never change text while the person types it.

## Links

- Each view, search and selection has its own link: put the item, time
  range, filters and choices in the URL. Opening it scrolls to the
  selection. Back returns to the previous view.
- A name links to its detail page. Show the useful link, not a raw ID.
- A section someone may share has a copy-link icon.
- Make a link with a token or an expiry when it is clicked, and show
  when it expires.

## Words

- Label every number and time with what it means and its unit:
  "queued 28 s", not "28 s for runners". Show waiting apart from
  running. Mark a total over incomplete data ("≥ 12 GB").
- Where many times are in UTC, show the current UTC time as a
  reference. Most apps need no clock.
- Short: "Query", not "Query Lake"; a file name, not the whole path; a
  sensible precision, with the full value on hover.
- Buttons are verbs.
- Explain a confusing step in one short paragraph on the page.
- No repeated words ("White white"), no placeholder titles
  ("untitled"). Avoid symbols that many fonts lack (⅒).

## Read and reach

- Text contrast at least 4.5:1: yellow text on white fails. Never show
  a state by colour alone: add a word or a shape.
- Whatever shows on hover is also reachable by touch or click (an info
  icon). A tooltip adds something new.
- Every control has a visible focus ring and works with Enter or Space.
  Tab order follows the visual order. Escape gets out. The main field of
  a form has focus; Enter submits.
- Shortcuts do not fire while typing in a field and do not take the
  browser's keys.
- No button or link inside another one. Repeated controls have
  distinct names for screen readers.

## Phones and narrow windows

- Works at 375 px, no sideways scroll at 320 px: navigation, headers and
  long words wrap.
- Touch targets at least 44 px, with gaps. Respect the notch (safe-area
  insets).
- A desktop window fits a 1280 × 800 screen.

## Check it on screen

Tests passing is not enough: look at the real, running interface.
Open windows in a virtual machine or a headless browser, never on the
person's desktop.

1. Take screenshots: light and dark; 1280, 800 and 375 px wide; hover
   and focus; every state the change touches, including errors, empty,
   and much more data (long names, many rows). For a change, before and
   after. Look at each one yourself. Where the tool that reads files
   is refused (a sandboxed session), a command shows a picture: Claude
   Code shows a line `data:image/png;base64,…` as one when it is the
   call's only output, with nothing else printed on stdout or stderr
   (the session's notes name a command that prints it, if there is
   one).
2. Click every new button and link, end to end. Run a flow as a new
   person: logged out, in a private window.
3. Add a browser test for new states; have a separate reviewer judge
   the screenshots for clarity, consistency and alignment.
4. Tell the person where it appears (web, phone app, terminal) and how
   to open it.
