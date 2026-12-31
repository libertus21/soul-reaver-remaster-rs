# Reverse-engineering toolkit

This page covers the tools used to learn how the original game works. Each one
answers a question about the game data or the game module. The answers then
go into `docs/notes/` and the engine.

**Repository rules (`AGENTS.md`).** Every output below stays in a scratch
folder outside the repository: a decompiler dump, Ghidra databases, raw bytes,
and addresses or offsets inside the game module. Only the conclusions are
committed: role names, constants and file offsets of the data formats. The
game folder is read-only.

## 1. Data tools built into the program

These are ordinary commands of `soul-reaver-remaster-rs`. They read
`BIGFILE.DAT` (or a module) and print text; nothing is written.

| Command | What it answers | Used for |
|---|---|---|
| `--level-objects --bigfile <DAT> --group <PREFIX>` | Every placed object of a level family, plus its per-instance parameter list (`params=command:args`) | Seeing how a given monster is set up in a given room |
| `--param-census --bigfile <DAT>` | All 6142 placed records: for each parameter command, how often it is used, which names carry it and its most common arguments | Finding which commands matter and their value ranges (`docs/notes/monster-params.md` §2) |
| `--flag-census --bigfile <DAT> [--name <NAME>]` | The placed records' flags word, per value and per name | Placed-flag research (`docs/notes/placed-flags.md`) |
| `--actor-census --bigfile <DAT>` | Every actor model, with one `variant` line per monster variant record (scale, sense radius, turn rate, behaviours, spectral byte) | Checking a guessed record layout against all models at once (`monster-params.md` §6) |
| `--object-info --bigfile <DAT> --entry <N> --actors` | One model's counts and actor block offset | Locating a record before reading it |
| `--pe-read --dll <MODULE> --va <HEX> [--count <N>]` | 8-byte words of the game module at a virtual address, mapped through its section table | Reading pointer tables that the decompiler shows only as one symbol, such as the monster state table of (entry, process) pairs |
| `--play --headless ... --input-script <SPEC>` | The engine's deterministic run, with the measured realm and health line | Checking a modelled rule against numbers |
| `--play --headless ... --route <PLAN>` | A way through the levels, found by trying moves on copies of the game, and the input script that walks it again ([play mode](../play-mode.md)) | Seeing whether a room can be passed, and what stops him |

**Typical loop for a data format:**
1. Read the code that consumes the record, in the decompiler dump (§2).
2. Write down the offsets it reads.
3. Make one of the commands above print those fields for every file.
4. Keep the layout only if every file gives sensible values. For example, the
   monster variant record was confirmed when only the spectral monsters
   carried the spectral byte and only the bosses the boss flag.

## 1b. The Python scripts (`tools/py/`)

These are the original research scripts. They came before the Rust commands
and are kept because they are quick to change while a format is still being
guessed. Each one is self-contained, reads the game read-only and takes its
paths as arguments. Run them with `python -I` (Python 3, standard library
only).

| Script | What it does | Rust equivalent |
|---|---|---|
| `level_params.py <DAT> <unit,unit or *> [--names a,b]` | Prints every placed object's per-instance parameter list, unit by unit, optionally only for some names. This is the script that found the `+0x30` list (`monster-params.md` §1). | `--level-objects` |
| `param_census.py <DAT>` | For every parameter command over the whole archive: uses, names and top argument lists, plus null, list and unterminated counts. It proved that all 729 lists decode. | `--param-census` |
| `monster_variants.py <DAT> [--dump]` | Finds every monster record (signature `0xACE00065` behind `+0x1C`) and prints its fields and variants. `--dump` adds hex dumps of the record and each variant, which is how the widened layout was matched (`monster-params.md` §6). | `--actor-census` variant lines |
| `loose_levels.py <game data dir> [--units]` | The cut and the 1998 demo levels beside the archive: texture pages, placed objects, names that repeat in the archive (`loose-levels.md`). | none |
| `floor_points.py <UNIT.PCM> [count]` | Suggests places to stand: the largest walkable floors of a loose unit, their middle and the free height above. It chose the starts of `experiences/original` (`level-editor.md` §7). | none |
| `room_gaps.py <game data dir> <archive\|cut\|demo> <UNIT> [min size]` | Finds the openings a level was built with: trigger faces that lost their link and holes in the mesh, with box, width, height and direction to compare with the other side. It placed the doors of `experiences/original`. | `level_params.py`, `loose_levels.py`, `unit_portals.py` |
| `unit_reach.py <DAT> [unit]` | Follows the doorways from a unit (`under1`, the start of a new game) and prints which units they join, the farthest ones and the warp gates (`unit-doorways.md`). Run it from `tools/py`, without `-I`, because it imports two other scripts. | `engine::region` |
| `object_paths.py <DAT> [object]` | Lists the placed objects that move along a path: keys, frames, how it repeats and whether it starts by itself (`object-paths.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `physical_objects.py` |
| `physical_objects.py <DAT> [class]` | Prints the records that make an object a door, a switch or a block (`physical-objects.md`). Run it from `tools/py`, without `-I`, because it imports another script. | `monster_variants.py` |
| `doors_in_walls.py <DAT> [name...]` | Compares the direction of placed doors and switches with the walls around them, turned as their records say and not (`object-rotation-field.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `room_gaps.py` |
| `torches_in_walls.py <DAT> [object]` | In which order a placed object's angles turn it: how many torches lean through a wall in each (`object-rotation-field.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `room_gaps.py` |
| `terrain_groups.py <DAT> [unit]` | Checks that every face is in one terrain group and counts their flags, or lists one unit's groups and which one closes each door (`terrain-groups.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `unit_portals.py` |
| `vertex_objects.py <DAT> [unit ...]` | Counts the parts of the levels whose vertices move or change colour, and lists those of the units given: flags, frames, vertices (`vmo-table.md`). Run it from `tools/py`, without `-I`. |
| `monster_routes.py <DAT>` | Lists the monsters placed to walk about or to go round by marks (`monster-wander.md`). Run it from `tools/py`, without `-I`. | `level_params.py`, `level_marks.py` |
| `level_marks.py <DAT>` | Counts the marks of every level, by the high bits of their number (`path-planner.md`). Run it from `tools/py`, without `-I`. | `level_params.py`, `unit_portals.py` |
| `line_between.py <DAT> <unit> x,y,z x,y,z` | Lists the terrain faces that a line between two places enters from the front, there and back, at the heights that the planner tries (`path-planner.md`). Run it from `tools/py`, without `-I`. | `level_params.py`, `terrain_groups.py`, `unit_portals.py` |
| `event_attributes.py <DAT> [unit]` | Counts what the event scripts of all the levels read and do, by kind of object, or prints one unit's scripts as text, with the number, place and turn of the objects that share a name (`event-runtime.md`, `gas-and-steam-rooms.md`). Run it from `tools/py`, without `-I`, because it imports another script. | `level_params.py` |
| `scripts_by_unit.py <DAT>` | Lists the conditions of the scripts that ask in which other unit Raziel is, and what they do (`event-runtime.md`). Run it from `tools/py`, without `-I`. |
| `boss_zephon.py <DAT>` | Prints the numbers, clips, attacks and spheres of Zephon and of his legs, the egg and the sting, and where the faces of `cathy55` that sting are (`zephon.md`). Run it from `tools/py`, without `-I`. |
| `boss_dumah.py <DAT>` | Prints Dumah's numbers, clips and spheres, and the marks of `nightb3` and `nighta4` (`dumah.md`). Run it from `tools/py`, without `-I`. |
| `boss_rahab.py <DAT>` | Prints Rahab's numbers, clips, shot and spheres, and the marks of `aluka6` that he watches (`rahab.md`). Run it from `tools/py`, without `-I`. |
| `boss_kain.py <DAT>` | Prints the marks of the Pillars and of `chrono1` and Kain's numbers, clips, attacks and lights (`kain.md`). Run it from `tools/py`, without `-I`. |
| `boss_melchiah.py <DAT>` | Prints the marks of his level, the levels with bars he could pass, and his record (`melchiah.md`). Run it from `tools/py`, without `-I`. |
| `script_gaps.py <DAT> <REGEX> if\|do [LINES]` | Lists the levels whose scripts ask (`if`) or do (`do`) something, by a pattern over the text of `event_attributes.py` (`constrict.md`). Run it from `tools/py`, without `-I`. |
| `clip_effects.py <game folder> [model]` | Lists the effects that the animation clips start, by object, and with a model also by clip and decoded (`particles.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `effect_census.py` |
| `foreign_objects.py <DAT> [all]` | Lists the shots of the scripts (or every use) whose camera object stands in another level, where it is and how many doorways away (`live-scenes.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `event_attributes.py`, `unit_portals.py` |
| `roam_levels.py <exe> <DAT> [seed] [ticks] [unit...]` | Plays every level headless with a random walk and reports errors, falls out of the level, doorways crossed and ticks against walls (`player-physics.md` §7). The same seed repeats the same walks, to compare two builds. Run it from `tools/py`, without `-I`, because it imports `level_params.py`. | - |
| `walk_doorways.py <exe> <DAT> [part of parts] [unit...]` | Walks Raziel straight through every doorway between units, from both sides, and says which he crosses, to compare two builds (`player-physics.md` §7). Run it from `tools/py`, without `-I`, because it imports other scripts. | `unit_portals.py`, `level_params.py` |
| `win_fight.py <exe> <game folder> <unit> <script file> <faces> [kills] [seed]` | Looks for an input script with which Raziel stuns the vampires of a room and throws them into water or onto spikes. Used for `train9` (`docs/notes/new-game-path.md`) |
| `unit_portals.py <game data dir> [archive\|cut\|demo] [UNIT]` | The doorways between units: checks doorways, trigger faces and twins on a whole set, or lists those of one unit (`unit-doorways.md`). | `level_params.py`, `loose_levels.py` |
| `unit_ids.py <BIGFILE.DAT> [unit ...]` | Every unit's own id (header slot `0x3E`) checked against the monsters' allowed-zone lists (`monster-perception.md` §5). | none |
| `placed_rotation.py <BIGFILE.DAT> [name ...]` | Census of the placed record's rotation (`+0x18`): range, quarter turns and common values per axis, plus the facings of the named objects (`object-rotation-field.md`). | `--level-objects` (`rot=`) |
| `monster_attacks.py <DAT>` | Prints each variant's turn rates, raw combat block and attack list, every attack record it uses, its strikes from far (`monster-combat.md` §8c), its hands, and the two bones it bleeds from (`particles.md` §11). This is how the attack fields, the chances and the load-time reach were matched (`monster-combat.md` §1 to §3). Run it from `tools/py`, without `-I`, because it imports `monster_variants.py`. | `--actor-census` `moves` lines, which add the speeds |
| `player_attacks.py <DAT>` | Prints every combo of Raziel, for every weapon, with its clips, timing, push and damage. This is how the record in `player-combat.md` §1 was matched. Run it from `tools/py`, without `-I`, because it imports `monster_variants.py`. | `player_moves` |
| `character_animations.py <game data dir> [model...] [--markdown]` | Tells which animation every character plays for every action, with the clips it borrows from other models. It made the table in `how-it-was-deciphered.md` §3.1. Run it from `tools/py`, without `-I`, because it imports `monster_variants.py`. | `monster_anim` |
| `carried_effects.py <game data dir>` | Lists the effects of the shared tables that work on what their object carries, always the Soul Reaver, and the clips that start them (`particles.md` §19). | Run inside `tools/py` without `-I`. |
| `bolt_kinds.py <game data dir>` | Lists the bolts that he throws: the sphere, the effects and the sounds of each kind, and his throw records (`soul-reaver.md` §6). | Run inside `tools/py` without `-I`. |
| `fixtures.py <DAT> [object ...]` | Lists the objects that he works with what he holds: what each way takes and does, his clip, how near and how high (`soul-reaver.md`). | Run inside `tools/py` without `-I`. |
| `shadow_census.py <DAT>` | Lists who has a shadow and between which bones (`shadows.md`) |
| `moving_room_textures.py <DAT> [unit ...]` | Lists the textures of the rooms that move: place, frames, pages, records and faces (`room-textures.md` §5.3) |
| `moving_textures.py <DAT> [object ...]` | Lists the objects with textures that move: faces, frames, how long each stays, the highest page and the levels (`object-textures.md` §5.2). | Run inside `tools/py` without `-I`. |
| `hit_shapes.py <DAT> <object>...` | Prints an object's flags, the way it breaks and the faces, spheres and boxes of every bone (`struck-things.md`). | Run inside `tools/py` without `-I`. |
| `body_spheres.py <DAT> [model]` | Prints the collision spheres of every model and the health, stun and healing of every monster variant (`player-combat.md` §4, `monster-combat.md` §8). Run it from `tools/py`, without `-I`, because it imports `monster_variants.py`. | `object::spheres` |
| `hours_census.py <DAT>` | Prints the light, back colour and fog of night, dawn, day and dusk of the 47 levels that have them, and the units where the clock stands still (`daytime.md`). Run it from `tools/py`, without `-I`. | none |
| `shade_census.py <DAT> [bit]` | Counts the faces of each room that halve the light of whoever comes down on them (`object-lighting.md`), or with `0x100` the ground that skinners go under (`monster-burrow.md`). Run it from `tools/py`, without `-I`. | `level_params.py` |
| `light_census.py <DAT> [unit ...]` | Reads the material and spectral light lists of every level, Raziel's own two groups and the group bytes of the placed objects: counts, unit directions, records past the list; or the groups of some units (`object-lighting.md`). Run it from `tools/py`, without `-I`, because it imports `level_params.py`. | none |
| `music_census.py <MUSIC dir> [--dll <sr1.dll>]` / `... --dump <TRACK> <SEQUENCE>` / `... --levels <BIGFILE.DAT>` / `... --variables` | Reads every music sequence: tracks, waits too long to ever play, channel and meta events by kind, and the zones' modes, fine tuning and bend ranges; or prints one sequence's events a track a line. With `--dll` it finds the pitch, semitone and gaussian tables in the executable by their values and checks them against `src/music.rs` and `src/spu.rs`, and the "studio medium" reverb registers and work-area start against `src/reverb.rs` (`music.md`). With `--levels` it reads every level's two-letter track and checks that both realm versions are in the folder. With `--variables` it lists, for each track, the variables its conditional jumps test and the values they compare against (`music.md` §8). | `--music`, `engine/score.rs` |
| `block_census.py <DAT>` | Lists every physical object with the push bit: its record (family, type bits, two words), its animation list entry by entry (own keylist or a reference into `paths`), and the levels that place it; then the entries of `PATHS.SRA` (`push-blocks.md`). Run it from `tools/py`, without `-I`. | `docs/notes/push-blocks.md` |
| `water_levels.py <DAT> [--all]` | Prints the water surface height of every unit that has water: the stored header word, the height worked out from the first level water face, how many water faces there are and the first terrain group's offset (`docs/notes/water.md`). Run it inside `tools/py` without `-I`. |
| `climbable_walls.py <DAT>` | Counts the faces Raziel can climb in every unit: the texture record of each face (trigger faces left out) and its attribute bit `0x200` (`docs/notes/wall-climbing.md`). Run it inside `tools/py` without `-I`. |
| `bars_census.py <DAT> [unit]` | Counts the faces of bars of every unit, or lists each upright plane of them in one unit (`docs/notes/bars.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `unit_portals.py` |
| `ability_grants.py <DAT>` | Lists the event script actions `player.6F = n` that give Raziel an ability, with the unit and the bit `1 << n` (`docs/notes/abilities.md`). Run it inside `tools/py` without `-I`. |
| `sound_census.py <DAT> [object ...]` / `... --level <unit ...>` / `... --loose` | Reads every sound bank and what objects and levels play from them: counts, copies that differ, numbers without a sound, or the list of one object or level (`sounds.md`). With `--loose` it compares the loose `.PMF` banks beside the archive with its own copies. Its `path_hash` finds any archived file by its path. Run it from `tools/py`, without `-I`, because it imports `level_params.py`. | none |
| `weapon_census.py <DAT>` | Every physical-object record of family 0 (weapons) and 3 (interactive): type bits, damage, class, spheres, light, and whether a wall object holds a weapon (`weapons.md`). Run it from `tools/py`, without `-I`, because it imports `monster_variants.py`. | none |
| `corpse_census.py <DAT>` | Every monster placed dead (initial behaviour 13): how it died, the id of its placed soul and the objects within 1000 of it (`weapons.md` §6). Run it from `tools/py`, without `-I`, because it imports `level_params.py`. | `level_params.py` |
| `paint_census.py <DAT> [TEXTURES.BIG]` | How faces are drawn, by the high bits of their texture word, and how many show a texel without alpha (`transparent-faces.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `monster_variants.py` |
| `effect_census.py <DAT> [object]` | The effects every object starts with and, for one object, its emitters, glows, rings, bolts, flashes and trails decoded (`particles.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `monster_variants.py` |
| `airborne_monsters.py <DAT>` | The monsters placed more than 400 above the floor, or with none under them, and what they land on (`monster-params.md` §8). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `deadly_ground.py` |
| `deadly_ground.py <DAT> [unit]` | The terrain groups that give sun, shade, fire or water, and what is under each monster of the units in the sun (`vampire-deaths.md` §5). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `terrain_groups.py`, `unit_portals.py` |
| `wound_marks.py <DAT>` | The colour that a blow leaves on the skin of every monster variant, its health and healing, and the bone of the model's first vertex (`particles.md` §16). Run it from `tools/py`, without `-I`, because it imports `monster_variants.py`. | `VariantMoves::mark` |
| `realm_objects.py <DAT>` | The models that are only there in one realm, and those of both (`particles.md` §18). Run it from `tools/py`, without `-I`, because it imports `monster_variants.py`. | `cast::Manner::realm` |
| `torch_census.py <DAT>` | The weapons that burn and the keys of their light (`torch-light.md`), the fires that light them and the levels that have either (`weapons.md` §8). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `monster_variants.py` |
| `find_way.py <EXE> <DAT> <SRA folder> <seconds> <unit=script> <goal>...` | Searches the `--input-script` that takes Raziel through the doorways, walking, jumping and gliding, and says where he got to when it finds none (`new-game-path.md`). Run it from `tools/py`, without `-I`, because it imports other scripts there. |
| `solid_objects.py <DAT>` | Lists the placed objects that stop Raziel with a shape of their own: header flags, faces, boxes, bones, clips and levels (`object-paths.md`). Run it from `tools/py`, without `-I`, because it imports other scripts. | `monster_variants.py`, `roam_levels.py` |
| `updrafts.py <DAT>` | Prints the records of the columns of rising air and where the levels place them (`player-physics.md` §5h). Run it from `tools/py`, without `-I`, because it imports other scripts. | `monster_variants.py`, `roam_levels.py` |
| `puzzle_census.py <DAT> [folder]` | Lists what the scripts of each level wait for from the player and what they open; with a folder it writes the scripts of every level there |
| `floor_map.py <DAT> <unit> <step> [--spectral] [--move <group>=<height>] [--box <x0> <x1> <y0> <y1>] [--places]` | Prints the heights of the floors of a level on a grid, in either realm and with a group moved as a script does; `--places` lists the patches that he can stand on | Finding the way through a room with many ledges, and planning it for `--route` |
| `solve_blocks.py <EXE> <DAT> <work folder> <plan file>` | Finds how to push, pull and roll blocks to their places and turns by trying every step in the game itself, and leaves a saved game after each. It puts Raziel beside the block: that he can walk there is not checked (`glyphs.md`, `gas-and-steam-rooms.md`). Run it from `tools/py`, without `-I`. |
| `glyph_powers.py <game folder>` | What each power of a glyph costs, how far its wave goes, and the clips he does for it with the key that lets the wave go (`glyphs.md`). Run it from `tools/py`, without `-I`. |
| `pickup_census.py <DAT>` | Every object Raziel takes by walking up to it (family 5): kind, amount, reach and the levels that place it (`player-health.md` §5b). Run it from `tools/py`, without `-I`, because it imports other scripts there. |
| `wall_weapon_census.py <DAT>` | The weapons Raziel pulls out of walls and floors, with their raw records, and the levels that have them (`weapons.md` §9). Run it from `tools/py`, without `-I`, because it imports other scripts. | `level_params.py`, `monster_variants.py` |
| `pe_find_refs.py <module> va <hex-va> [context]` / `... string <text> [context]` | Lists every 8-byte word in the module equal to an address, or to the place a string is stored, with the words around it. It found the kind registry: searching one kind table's address shows the (model flags, table) pairs around it (`monster-params.md` §8). | none |
| `progress.py [--write\|--check]` | Counts the lines of `docs/state.md` and makes the table of percentages of `README.md`. It never reads the game. | none |
| `pe_va_read.py <module> <hex-va> [count]` | Reads 8-byte words of the game module at a virtual address through its section table. | `--pe-read` |

**How to extend.** Start a new layout guess as a Python script. Once a census
over the whole archive agrees, port it to a Rust command and keep both.
Every new script must state its usage, take its inputs as arguments and keep
its output outside the repository.

## 2. Decompiling the module with Ghidra (headless)

Ghidra 12 runs headless; the project lives outside the repository. Import and
analyse once, then run scripts against the saved analysis with
`-noanalysis -readOnly`:

```sh
analyzeHeadless <project-dir> <project-name> -import <game>/1/sr1.dll
analyzeHeadless <project-dir> <project-name> -process sr1.dll -noanalysis -readOnly \
    -scriptPath <scripts-dir> -postScript DumpAll.java <scratch>/all.c
```

Both scripts below are also files under `tools/ghidra/`; pass that folder as
`-scriptPath`.

### 2.1 `DumpAll.java`: every function to one text file

```java
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.listing.*;
import java.io.*;
public class DumpAll extends GhidraScript {
  public void run() throws Exception {
    PrintWriter w = new PrintWriter(new FileWriter(getScriptArgs()[0]));
    DecompInterface d = new DecompInterface();
    d.openProgram(currentProgram);
    FunctionIterator it = currentProgram.getFunctionManager().getFunctions(true);
    while (it.hasNext() && !monitor.isCancelled()) {
      Function f = it.next();
      DecompileResults r = d.decompileFunction(f, 60, monitor);
      w.println("//==== " + f.getName() + " @ " + f.getEntryPoint());
      if (r != null && r.decompileCompleted()) w.println(r.getDecompiledFunction().getC());
    }
    w.close();
  }
}
```

The dump is the working base: every later question is a `grep` over it.

### 2.2 `Refs.java`: who references an address

Give the output file first, then the addresses to look up.

```java
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import java.io.*;
public class Refs extends GhidraScript {
  public void run() throws Exception {
    String[] args = getScriptArgs();
    PrintWriter w = new PrintWriter(new FileWriter(args[0]));
    for (int k = 1; k < args.length; k++) {
      w.println("== refs to " + args[k]);
      for (Reference r : getReferencesTo(toAddr(args[k]))) {
        Function f = getFunctionContaining(r.getFromAddress());
        w.println("  " + r.getFromAddress() + " " + r.getReferenceType()
            + " in " + (f == null ? "?" : f.getName()));
      }
    }
    w.close();
  }
}
```

Data references (not calls) to a function point at the tables that hold it.
This is how the monster kinds' function tables and their state override
lists were found.

### 2.3 Shell helpers over the dump

```sh
# Print one function's body: show <hex-without-FUN_>
show(){ n=$(grep -n "^//==== FUN_$1 " all.c | cut -d: -f1)
        e=$(awk -v s=$n 'NR>s && /^\/\/==== FUN_/ {print NR; exit}' all.c)
        sed -n "$((n+1)),$((e-1))p" all.c; }

# Which function contains line N of the dump
enclosing(){ awk -v n=$1 'NR<=n && /^\/\/==== FUN_/ {x=$2} END{print x}' all.c; }

# Every caller of a function, with the calling line
callers(){ for l in $(grep -n "FUN_$1(" all.c | cut -d: -f1); do
             echo "$l $(enclosing $l): $(sed -n ${l}p all.c | sed 's/^ *//')"; done; }

# How often each constant is passed to a function (e.g. a state switch)
grep -o "FUN_<hex>(param_1,[0-9a-fx]*)" all.c | sort | uniq -c
```

**Recipes that produced the current notes:**
- **A global.** Grep its `DAT_` name for writes (`DAT_x = `) and reads, and
  name it by what the writers store. That is how `morph_type` was told apart
  from a save flag.
- **A field of a runtime record.** Grep `+ 0x<offset>)` together with the base
  pointer's offset (e.g. `+ 0x2c0)` for the monster AI block).
- **A state table.** Find the lookup function, which returns
  `&TABLE + state * 2`. Read the table with `--pe-read`, then measure each
  function's size in the dump.
- **A file layout.** The module is 64-bit, while the data files keep the
  original 32-bit layout. Map a runtime offset back to the file by removing
  4 bytes per preceding pointer, then confirm with a census command (§1).

## 3. Checklist before committing a finding

- [ ] The note says how it was established, and marks each claim CONFIRMED,
      INFERRED or UNKNOWN.
- [ ] No address, listing, decompiled body or game byte is in the diff.
- [ ] A census over the whole archive agrees, or the exceptions are listed.
- [ ] `cargo test` passes and the headless digests are unchanged, or the
      change is explained.
