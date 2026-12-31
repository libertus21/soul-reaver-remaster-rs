# Things that are struck and things that break

`src/engine/touch.rs`. Bells ring when Raziel strikes them, and scripts break
windows, doors and valves. Status: read in the binary (CONFIRMED) unless a line
says otherwise.

## Struck

`object.3C` asks whether Raziel struck an object. Three levels ask it, all of the
bell `bellsc`: `cathy40`, `cathy49` and `cathy68`. Each also wants him in the
material realm (`player.15 == 1`).

- What marks it: the spheres that hit (id `9`) of his hands, or of the weapon in
  his hand. A thrown weapon does not. The Soul Reaver and its bolts do.
- The mark stays until a script asks. Asking clears it, so one blow counts once.
- The original keeps a second mark for parts of the level. No script of any level
  asks for it, so the engine does not keep it.

`bellsc` has two spheres of radius 281, 448 and 255 over its place. The engine
tests every sphere of an object that does not itself strike, in the resting model
turned as the object is. Objects that only have boxes or faces are not marked: no
script asks for one.

The [force bolt](force.md) leaves marks of its own.

## Broken

`object.04 = n` ends an object. 24 levels use 5.

| `n` | What happens |
|---|---|
| 0 | nothing to the object; if it is gone, `object.3E = 1` can bring it back |
| 6 | it is gone, and throws something, not read |
| 1 | the same, but in pieces with the bit `0x8000` in its header |
| 2, 5 | it goes to pieces and is gone |
| 3, 4 | it is gone |
| 7 | it changes how it is drawn; not done |
| 256 or more | a monster dies, by cause `n - 256`: 0 fire, 1 the sun, 2 water, 3 sound; 4 and more are other blows, done as a plain death |

Only `cathy38` kills a monster so, by sound: it plays its action `0x2B` once, falls over and
is dead. Its health does not count, and one that is dead already stays as it is.

The pieces are those of a broken urn ([weapons](weapons.md) §10). How they fly is
in the object's tuning (`+0x1C`): its second word points at the same 20 bytes. If
the tuning is that of a physical object, or there is none, the original takes fixed
numbers: speed 11 to 18, up 100, each face up to 4 more or less, 32 frames, fall -8.

A thing that ended does not come back unless a script does both, and `object.92` is true of it.

`tools/py/hit_shapes.py` prints the shapes, the spheres and the way an object
breaks.

## Limits

- The tuning's first word asks for more: bit 0 is another way to move the pieces,
  bit 1 a flag of the pieces. Neither is done.
- Without a window, a blow on each of the three bells sets its scripts
  off, and the same walk without the blow does not.
