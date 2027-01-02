# How the realm shift works (material ↔ spectral)

Raziel moves between two versions of every place: the **material realm** and
the **spectral realm**. In the game files they are **not two levels**. Each
unit is built once, in its material shape, and the file says how to deform it
into the spectral one. The full format and the rules for editing it are in
`docs/level-format.md` §5–§6; the evidence is in `docs/notes/realm-morph.md`.

**What the unit stores:**

- **Morph list.** For each vertex that changes: its index, its material
  ("home") position and a delta. The spectral position is `home + delta`.
  51 of 89 area units have one (11,386 vertices in total).
- **Spectral colours.** One extra vertex colour per vertex.
- **Two back colours and two fogs.** One pair per realm, in the level header.
- **A spectral offset on placed objects.** A torch, a monster or a portal can
  sit somewhere else in the spectral realm (177 records use it).

**What happens when you shift** (`Tab` and a left click in player mode):

1. **Request.** Going to the spectral realm is always allowed. Going back to
   the material realm needs full spectral health and a planar portal
   (`docs/notes/player-health.md`).
2. **Timer.** A timer runs from 0 to 1000 over **1.667 s** (50 original
   frames, 100 engine ticks).
3. **Weight.** The timer becomes a weight `w` with a cubic ease-in/ease-out:
   slow, then fast, then slow.
4. **Every frame**, with that weight:
   - every listed vertex moves to `home + delta·w`;
   - the walls and floors you collide with move with it;
   - every placed object with an offset moves to `position + offset·w`, unless
     it has already moved by itself (then the morph leaves it alone, as the
     original does);
   - vertex colour, fog and the background colour blend between the realms.
5. **End.** Positions snap exactly, and the original swaps in the spectral
   face normals and BSP spheres. From then on the objects of the other realm stand
   still, and he cannot use them: in the spectral realm no block, door, switch or
   crank answers him ([notes](notes/object-paths.md#the-other-realm-stands-still)).

This "distortion" of walls and objects is the whole visible effect. There is
no screen shader: the remaster's hooks for one are empty in this build.

**In this engine:**

- Reproduced 1:1: geometry, collision, placed objects, timing, the back
  colour, per-vertex colour and linear distance fog. In a level entered in
  the spectral realm the blue of the back and of the fog comes in slowly, as in the original.

To author your own spectral variant, see `docs/level-format.md` §5.1 (morph
rules) and §6.1 (object offsets).
