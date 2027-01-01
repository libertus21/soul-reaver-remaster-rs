# The title, the menus and the pause

What the original shows before a game, and how the engine does it. Everything
is read from the user's own install: `PIX\*.DDS`, `TEX\FONT*.DDS`,
`TEXT\<language>\STRINGS.TXT` and `COMMON.TXT`, and the letter tables inside `sr1.dll`. Nothing of
them is in this repository.

Code: `src/engine/title.rs` (pages, keys, fades, faces),
`src/engine/title_view.rs` (drawing), `src/engine/letters.rs` (letters),
`src/engine/settings.rs` (what the options keep).

## 1. The screen

| Fact | Status |
|---|---|
| The menus are laid out on 512 by 240 points, with the point (256, 120) in the middle of the window | CONFIRMED |
| There are two widths of a point. For the words with serifs and the faces it is as wide as high: a 16:9 window shows 427 across. For the items of a menu it is 292/512 of that | CONFIRMED (the menu falls in the frame of the picture, the faces on the sculpture's) |
| Three pictures fill the window: the title, the one with the sculpture (main menu and most pages) and a framed one (keys, music) | CONFIRMED |
| Each picture has a new version and the old one (`_HD`, `_OG`). The engine draws the new one | CONFIRMED |

A window that is not 16:9 gets black bars: the pictures are 16:9.

## 2. The letters

**Gothic letters** (items of a menu), on `FONT0`. A table has 99 cuts of the
sheet: x, y, width, height and drop, 16 bits each, on a sheet 256 wide; a
negative size is mirrored. After it, three signed bytes for each letter: its cut,
one for a mark on it and one for a mark over it, or -1. A letter takes the widest
of its cuts and 1 more; a space and an unknown letter take 8. Capitals are the
small letters. The first unit of a cut, to the right and down, is left out: it
belongs to its neighbour. Cyrillic is there; Japanese and Chinese are not.

**Serif letters** (keys, advice), on `FONT1` to `FONT4`. A table of 36-byte
records in the order of the characters: character, width, number of pieces (0 to
2) and for each piece its cut and where it goes. After it the cuts, 28 bytes each:
sheet, x, y, width, height, and where it goes from the pen on the base line. From
character `0x120000` on they are the buttons of the pads. A text names one as
`<joy-a>`; the first 18 are the Xbox pad's ([pad](pad.md) §2).

Both are found by their shape when the menu opens (`Letters::of`). No address is
stored. The module has other serif tables: the right one has the pads.

A text that these letters cannot write uses the window's own font.

## 3. The title

- Two lines around x = 325, on the base lines 153 and 165, at size 0.48 (0.35
  in French): the word of line `0x22` and the key.
- Their colour goes from grey (192, 210, 210) to yellow (192, 192, 64) and back in
  60 frames: 10 still, 20 to change, 10 still, 20 to go back.
- The key takes 20 frames to go to black. The menu takes 20 to come from it.

## 4. The menus

| Fact | Status |
|---|---|
| Main menu: around x = 121 from y = 30, 190 wide, 14 for each line and 2 between items; Spanish begins 2 higher | CONFIRMED |
| Items: start `0x2E`, load `0x16`, options `0x1F`, launcher `0x199`, quit `0x26` | CONFIRMED |
| Up and down go round and pass over what cannot be chosen. Back leaves every page but the first | CONFIRMED |
| Chosen (128, 128, 128), plain (64, 64, 64), heading (88, 88, 104), not ready (16, 16, 24), where 128 is the letter as it is | CONFIRMED |
| At most 10 lines show. A longer menu rolls with the chosen one in the middle, under its heading | CONFIRMED |
| Loading a game: 32 slots, `N: --:--:--` when empty, and `done` | CONFIRMED |
| The foot names the keys with `CONFIRM` and `BACK` of `COMMON.TXT`; the first page has no back | CONFIRMED |
| It is at (256, 224), at size 0.45, on a dark strip that fades out in 5 points | CONFIRMED |
| Every key of the menu plays sound 5, at volume `0x5A` | CONFIRMED |
| No track is started for the menu; its sound bank has only effects | OBSERVED |

**The faces.** The sculpture has 8 faces with 7 more pictures each. One that rests
waits 6 seconds. Then it has one chance in 1500 on each frame to change: it goes
through its pictures, two frames each, and stays with eyes open until the same
chance takes it back.

## 5. The pause

`Esc` holds the game with the player's camera. The picture stays, its sounds and
voices wait and the music goes on (INFERRED).

| Fact | Status |
|---|---|
| Around x = 256 from y = 60, 256 wide, for it and for the options opened from it | CONFIRMED |
| Items: `0x21` as heading, resume `0x27`, save `0x29`, options `0x1F`, quit `0x26`. Quitting asks first: `0x25`, no `0x1A`, yes `0x3C` | CONFIRMED |
| Back on the first page resumes | CONFIRMED |
| A panel goes behind the text, 12 points past it at the sides and 5 above and below. It halves the picture twice. Its corners go down 40, 30, 20, 15, 10, 8, 6, 5, 4, 3, 2, 2, 1, 1, 1, 0 points, one column each | CONFIRMED |

Quitting goes to the title, and a game started from there is a new one.

**Saving.** The page has the heading `0x29`, the 32 slots and `done`.

| Fact | Status |
|---|---|
| It opens on the slot used last, as the page for loading does. Saving and loading change it | CONFIRMED |
| A slot in use shows `N: HH:MM:SS`, the time played. When saving, the chosen one is in brackets | CONFIRMED |
| An empty slot is written at once, and the pause comes back | CONFIRMED |
| One in use asks first: `0x20`, yes `0x3C`, no `0x1A`, beginning on yes. No goes back to the slots | CONFIRMED |
| Saving is not ready at certain moments, by flags of the game. Here, while a scene runs | INFERRED |

What is kept is in [saved-games](saved-games.md).

## 6. The options

Only the left and right arrows change a value.

| Page | Items |
|---|---|
| `0x11E` | compass `0x124`, hints `0x125`, hints about what can be used `0x126`, day and night `0x127` |
| `0x11F` | sound `0x2C`, music `0x18`, speech `0x39`, from 0 to 10 |
| `0x120` | language `0x12B`, speech `0x39`, subtitles `0x12A` |
| `0x121` | keyboard `0x5A`, pad and vibration (`COMMON.TXT`), sensitivity `0x133` from 1 to 10, the two axes `0x135` and `0x134` |

- A volume `n` is `(127 n + 9) / 10` of 127, and it is squared (CONFIRMED for
  speech; the drivers square the others).
- The languages go round in the order EN, DE, FR, IT, ES, JA, CN, RU, PT. There are
  no voices in Chinese.
- The values are kept in `.sr1_settings.txt`, in the user's folder. `--lang` goes
  over the languages in it. A headless run does not read it.
- The values it starts with (volumes at 10, sensitivity 5) are ours. 5 is the speed
  the mouse had.

## 7. The keys

The keyboard item of `0x121` opens a page with a line for each action. `keys.rs` has them.

| Fact | Status |
|---|---|
| Heading `0x5A`; forward `0x6B`, back `0x6C`, left `0x6D`, right `0x6E`, jump `0x6F`, action `0x72`, aim `0x71`, devour `0x70`, crouch `0x73`, map `0x75`, sneak `0x74`, look around `0x76`, glyphs `0x78`; reset `0x4F`, `OPT_SHORTCUTS` of `COMMON.TXT`, `done` | CONFIRMED |
| Accept on a line waits: it shows `???`, and nothing else moves. The next key is its key. `Esc` leaves the old one | CONFIRMED |
| When another action has that key, it gets the old one | CONFIRMED |
| `Enter`, `Esc` and `F1` to `F12` cannot be chosen, and it goes on waiting. The buttons of the mouse can | CONFIRMED |
| At first: `W` `S` `A` `D`, `Space`, left click, `Q`, `E`, `Ctrl`, `C`, `Shift`, right click, `Tab`, in the order of the page | CONFIRMED |
| The names begin at x = 56 of the menus from y = 32. The keys end at x = 370 of the serif letters, at size 0.6 and 11 under the top of the line | CONFIRMED |
| The panel goes from x = 36 to 476. From the title it has a picture of its own, `BIG_BKGDMENU_HD` | CONFIRMED |
| The mouse turns the camera without any button held | CONFIRMED |

- The mouse is held in the window while he is played, and free in the menus.
- `Tab` opens the ring of the [glyphs](glyphs.md). Held, the other keys use a power at once.
- The keys are in `.sr1_settings.txt`, by the number of the action.

The pad's item opens the same page for its buttons ([pad](pad.md) §2).

## 8. What the engine does not have yet

- This item shows as not ready: the page of the shortcuts among the keys.
- There is no launcher, so both ways out close the window.
- The version of the game in the corner, the company logos and the intro film.
