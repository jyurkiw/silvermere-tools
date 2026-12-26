# Browser tests

Playwright tests of `smt serve`, run headless in a browser of their own. Each spec covers one part of the site:

| Spec | Covers |
|------|--------|
| `shell.spec.ts` | header, tabs, routing and the back button, the jump box, Reload |
| `items.spec.ts` | the Items list (filters, sorting), an item's page and its links, the narrow-screen layout |
| `reference.spec.ts` | Monsters, Classes (the experience table by race), Races and Spells |
| `rooms.spec.ts` | maps and rooms, a room's exit rules and spawns, Show on map |
| `shops.spec.ts` | shops by zone and type, sells and buys (buy-only items), links to rooms and the map |
| `characters.spec.ts` | the character list and filters, a sheet's sections, gear and place links, colour codes drawn as colours |
| `edit.spec.ts` | the edit forms on a character's page: the warning, saving money, giving an item, a change refused while a server runs |
| `settings.spec.ts` | the Settings tab: saving to and clearing from the test world's own `smt.toml` (put back at the end), the password never shown, refusals, light, dark and narrow |
| `packs.spec.ts` | the Packs tab: the list, a README drawn from its Markdown, `pack.toml` saved and refused, light, dark and narrow |
| `gangs.spec.ts` | the Gangs list (leader, members, founded, flags), a gang's members and flags |
| `help.spec.ts` | help topics (words before text in a search, colour codes as spans), social actions, the jump box |
| `map.spec.ts` | layout (north up), picking, the Rooms tab round trip, floors, the hover card, the context menu and ctrl-click to other maps, shop links, the colour switches, zoom and pan |

## Running

```sh
npm ci                                   # once
npx playwright test                      # all
npx playwright test e2e/map.spec.ts      # one spec
npx playwright test -g "hover card"      # by name
npx playwright test --headed             # watch it, in a window of its own
npx playwright show-trace e2e/results/<test>/trace.zip   # after a failure
```

`playwright.config.ts` starts the server through `e2e/serve.mjs`:
- **The world.** It runs the ignored Rust test `tests/e2e_world.rs`, which writes the test world into `e2e/.world`: `world.db` (SQLite), `smt.toml`, a MudPlay set in `set/` and two script packs in `scripts/`. The world is drawn as a diagram at the top of that file.
- **The server.** Then it runs `cargo run -- serve` on port 8472 against that world and its set. A fresh world is written every run.

**Browser.** Locally the tests use the installed Chrome (`channel: 'chrome'`), so nothing is downloaded. In CI they use Playwright's Chromium. Set `PW_CHANNEL` to choose another (`chromium`, `msedge`).

**Port.** 8472, or `PW_PORT`.

**Errors.** `fixtures.ts` fails a test on any page error, console error or HTTP error the page meets. A test that asks for a 404 on purpose lets it through with `allowErrors(page, /404/)`.

**The map.** The map is a canvas, so the tests find rooms through the page's own layout: `roomPoint(page, '1/4')` gives a room's place on screen, and `roomColour` gives the colour drawn there.
