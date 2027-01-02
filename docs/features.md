# What each part does

What is there of each part of the game, in detail. How much is done is in
[state.md](state.md).

## Levels, textures, models, objects

All 373 levels of the archive, the cut ones and the 1998 demo; glass, water, light and textures
with holes are see-through as in the original ([notes](notes/transparent-faces.md)).

## Going from level to level

The levels around Raziel are loaded, alive and visible. Doorways join 369 of the 373 from
`under1` ([notes](notes/unit-doorways.md)).

## Raziel: walk, sneak, jump, high jump, crouch, glide, fall, hang from ledges

He moves with the speeds and jumps of the original ([notes](notes/player-physics.md)); rising air carries him up in a glide; a jump or fall by a
ledge, the edge of a block or the sill of a doorway hangs from it, and he pulls himself up or
lets go ([notes](notes/ledges.md)).

## Camera behind Raziel, steering

`W` goes away from the camera, the mouse or the right stick of a pad turns it. It slides
round what comes between it and him, and with no room it goes to another side. The look button
puts it behind him while he cannot look. It tilts with the slopes and in a glide, looks down ahead of
him as he falls, and shows him and the enemy he faces together ([notes](notes/follow-camera.md)).

## Raziel against walls, steps and slopes

His real size, as one simple shape; he slides along walls and round corners, and down what is
steeper than 45 degrees with the original's speed and gestures, and passes under what leans over
him ([notes](notes/engine-collision.md)). He pushes against a wall that he walks into, and with
Melchiah's ability goes through bars in the spectral realm, with their green light on him, as on
Melchiah ([notes](notes/bars.md)).

## Animations

Raziel starts and stops his walk and turns on the spot with the game's clips
([notes](notes/raziel-animation.md)); [how they were deciphered](how-it-was-deciphered.md).

## Material and spectral realm, deformation, colours and fog

Both realms are the same level, which changes its shape, colours and fog
([how it works](realm-shift.md), [how they were deciphered](how-it-was-deciphered.md)).

## Light on rooms and objects

Rooms are as bright as their vertex colours say, with no light added
([notes](notes/engine-render.md)); each object takes its group of the level's three lights in
each realm, and Raziel and the monsters the colour of the floor under them; the scripts change
both. The models' own normals are not used ([notes](notes/object-lighting.md)).

Torchlight flickers, water and glyph rooms glow and ripple, and beams of light come and go,
frame by frame, with a table for each realm ([notes](notes/vmo-table.md)). The days go by, and
47 levels have their own light, sky and fog at night, dawn, day and dusk
([notes](notes/daytime.md)); at night the sun does not burn the vampires.

## Health, damage, dying

Health in both realms, blows, the pause after a blow, and dying. Souls and the health objects
give what they should ([notes](notes/player-health.md)).

## Fighting with claws

Combos standing and running
([notes](notes/player-combat.md)).

## Monsters: see, hear, chase, attack, dodge, be stunned, die

Melchiah can be fought and beaten in `skinnr9` ([notes](notes/melchiah.md)), and Kain at the
Pillars, who leaves the Soul Reaver ([notes](notes/kain.md)), and Zephon in `cathy55`, whose
eggs burn him and who leaves the climb ([notes](notes/zephon.md)), and Rahab in `aluka6`, whom
the light of eight broken windows burns and who leaves the swimming ([notes](notes/rahab.md)).

Dumah can be freed and fought in `nightb3`, follows Raziel through the eight doorways to
`nighta4`, and dies in its furnace, which leaves the constricting ([notes](notes/dumah.md));
those that chase find a way around what is between ([notes](notes/path-planner.md)). Humans
leave Raziel alone until he strikes them or kills one, which turns them all against him
([notes](notes/monster-perception.md)).

Hunters and worshippers hold their weapons and let them fall when they die, and the hunters with
flames throw them at Raziel. From far, the other hunters shoot arrows, morlocks and alukas throw
bolts, and worshippers their knives ([notes](notes/monster-combat.md)).

## Doors, gates and switches

Doors, gates, hatches, cranks, valves and levers work as in the original, with Raziel's gesture,
the scripts' conditions and their camera ([notes](notes/physical-objects.md)). Lifts, bridges
and sliding doors move when the scripts say so, and carry him ([notes](notes/object-paths.md)).
He pushes, pulls and rolls blocks, and a tap of the button shoves one a square ([notes](notes/push-blocks.md)).

## Event scripts and puzzles

The scripts of every level run inside the simulation and react to places, buttons, signals, the
realm and their own variables; they also push blocks and say how steep a floor Raziel stands on
([notes](notes/event-runtime.md)). They hide, show, open and move parts of the level, with
whoever stands on them and the water: gates, lifts and pistons
([notes](notes/terrain-groups.md)).

They know what Raziel stands on, does and has eaten: the platforms of the warp gates start their
scenes, and the soul that teaches him to eat opens the way in `train2`. The scripts of the rooms
next to Raziel's see him too, and can take him and the camera for their scenes. They read and
change what is in the rooms next to theirs, also before those are loaded
([notes](notes/event-runtime.md)).

They can say "this or that", ask whether a monster is dead or dying, and whether he holds a
block. They see whether blocks are on their marks, and with the ability from `nighta4` two laps
at a run around a dial turn it and around a monster stun it ([notes](notes/constrict.md)). They
hear Raziel strike a bell, and break doors, windows and valves into pieces
([notes](notes/struck-things.md)).

With the ability from `boss2` he throws a force bolt that hurts, pushes blocks and sets off what
waits for it ([notes](notes/force.md)).

With the Soul Reaver he opens the doors that ask for it, and it takes fire in the forge of
`aluka47`; with it burning he lights the brazier of `fire4` and wins the fire glyph, and with
the mallet of `soundg3` he strikes the bell that gives the glyph of sound. He swims up into the
drowned tower, lets the water of `tower11` rise with a block, and takes the glyph of water from
`tower8` ([notes](notes/glyphs.md)).

In `sunrm1` he comes back to the material realm while the turning beam is on the mirror, and
wins the glyph of sunlight. The way there, with the rooms of the gas and the steam, was played
in one go ([notes](notes/gas-and-steam-rooms.md)). Scripts also flood and drain rooms.
They make it snow and rain, and set how far the fog is ([notes](notes/weather.md)).

While he is in the spectral realm the doors, lifts and bridges of the material one stand still
and no block, door, switch or weapon answers him,
which is how he gets through a door that shuts too soon ([notes](notes/object-paths.md)); the
obelisks of `out15` and the mechanisms of `cathy7` and `pillars1` answer, and he reaches a door
that stands in the next room ([notes](notes/soul-reaver.md)). Some walls stop only blocks,
monsters or the camera, as in the original.

Each of the training rooms `train1` to `train9` can be passed, with the jumps, the glide, the
fights and the first block to push ([first rooms](notes/new-game-path.md)). The advice of the
tutorial is written on the screen with the keys you chose, in the language of `--lang`
([notes](notes/advice.md)), also when a door, a block, a weapon, a monster, a portal or a warp
gate is near him.

The puzzles were played room by room with scripted input, and [their notes](notes/puzzles.md) say
how each one is solved and what was done in parts. The whole game was not played in one go.

## Pushing blocks, climbing walls, swimming

Raziel takes hold of a block and pushes, pulls or moves it across one square with his own clips.
Walls and other blocks stop it, and a push where the floor ends sends it over the edge to the
floor below, however deep ([notes](notes/push-blocks.md)). The wheel of `gasrm1` and the pipe of
`htorm1` can be solved with them, and start the beam of the glyph of sunlight
([notes](notes/gas-and-steam-rooms.md)).

What is solid stops and holds him where its clip has it: the bellow of `htorm1` lifts him to the
way back. The walls and doors of the next unit stop him too, and he opens a door from both sides
([notes](notes/unit-doorways.md)). He can also push one through a doorway into the next unit. A
blow rolls a block a square over, and the scripts see how it is turned.

Each unit's water is read, and 25 tunnels and shafts are all water; deep water in the material realm forces the shift to spectral, as it
does before Raziel can swim ([notes](notes/water.md)).

With the ability (given by the script of `cathy55`, or by the Lost Levels and the demo;
[abilities](notes/abilities.md)), a jump against a climbable wall takes hold of it; he climbs
up, down and to the sides with the game's clips, goes over the top, and lets go with the jump
button ([notes](notes/wall-climbing.md)).

With the swim ability (from `aluka6`) he swims: the water damps his fall, he floats, kicks and
strokes along his body with the jump button, the stick turns and tilts him, and at the surface
he treads and swims along it until he can stand. The game's clips and speeds are used, and the
two spheres of his body meet the walls, doors and blocks ([notes](notes/swimming.md)).

The water shows light where somebody goes through it, with drops and a splash as they jump in,
and he leaves bubbles that end in a ring on the surface ([notes](notes/water.md)). Forward with
the button held dives from the surface; under water, crouch coils him and jump darts him out of
the coil, leaping out of the water if he reaches it.

In the water the camera comes nearer, follows him up and down, and tilts with his body as the
original's does ([notes](notes/swimming.md)).

## Finishing vampires, eating souls, the Soul Reaver, glyphs

A dead human's soul rises, floats, fades into the spectral realm, and flies to Raziel while he
holds `E`, with green lights that wind in to him; it gives him a fifth of a bar. Monsters, souls
and portals are only seen in their realm, and come and go bit by bit when it changes
([notes](notes/particles.md)). A beaten sluagh runs away until he sucks it in the same way.

The action button (left click) by a stunned monster lifts it over his head, where it struggles
in his hand until it breaks free, and the action button again throws it from there; a vampire in
water writhes, dies in its steam and gives its soul; the sun kills the young vampires he throws
into it and the fires of the levels burn those that come near, in flames from head to foot until
the body is black; a throw is aimed at a spike in reach, which impales it, or else at a fire, a
ray of sun or falling water.

The Soul Reaver is on his right arm while his hands are empty: in the material realm only at
full health, which it keeps, and always in the spectral one, in another colour
([notes](notes/soul-reaver.md)). He fights with it, with its own blows, damage and trail, and
the aim button (`Q`) finishes a weak vampire or a human, with sparks and bolts along the blade,
and the body breaks into pieces.

With the ability of the force bolt it throws bolts of its own, in both realms and in the colour
of its kind. He takes the glyphs that the puzzles leave, with their scenes, and their energy
([notes](notes/player-health.md)).

`Tab` opens the ring of the glyphs, where he chooses a power: each has its gesture, its cost,
its wave, what it does to monsters and the light that water and sunlight leave on them
([notes](notes/glyphs.md)) ([notes](notes/souls.md), [grab](notes/vampire-grab.md),
[deaths](notes/vampire-deaths.md)).

## Weapons

The action button by a staff, spear, torch or urn on the floor picks it up, with an orange light
in his hand, and he carries it; with empty hands, the action button also pulls the staffs, pipes
and stakes out of the walls; urns and boulders break into pieces when he throws them; a burning
torch he leaves goes on lighting the rooms around it, also from the next level; crouching puts
it down.

The action button with it in hand attacks with its own combo, reach and damage. By a stunned
vampire, or one that has not noticed him, the action button runs it through and leaves the staff
in the body; pulling it out wakes the vampire, and the corpses of the levels too.

Hold `Q` to aim and let go to throw, and hold the right button of the mouse too to aim by hand,
up, down and to the sides ([notes](notes/look.md)): a staff stays in a wall, or in a stunned or
unaware monster, and any other throw hurts. A burning torch sets fire to a vampire and goes out;
the action button at some fires lights it again, and water puts it out.

Fires, torches and souls burn with the original's flames, and animations and scripts throw their
sparks, fire, smoke, streaks, glows, rings, bolts and flashes, his blows leave their trail of
light, and blows draw blood, of a colour that depends on the victim, and leave red marks on its
skin that go as it heals; a weapon that goes through a vampire makes its blood burst out and
then run; fire turns it black; the glow of a sluagh or a wraith shows its health, and without
health it turns half transparent ([notes](notes/weapons.md), [particles](notes/particles.md)).

A torch he takes or lights throws its flickering light on the room, on him and on the monsters
([notes](notes/torch-light.md)).

## Travelling by warp gate

The action button in the middle of a gate looks through it, left and right choose one of the 14
rooms, forward walks there when both gates are on. A spiral covers the gate while its room
changes ([notes](notes/warp-level-selection.md)).

## Coming back after dying, saving

A saved game keeps what Raziel is and how he left each level: its events, its dead, its doors,
lifts, blocks and monsters ([notes](notes/saved-games.md)). The pause saves in 32 slots, and the
main menu loads them: he wakes up in the Elder God's room, as in the original. `--load-save` and
`--write-save` do it with a file.

When he dies the picture turns and burns out to white, and he wakes there too, with all he has
([notes](notes/player-health.md)).

## Bosses and scenes

The 156 scenes of the levels run live, with a window and headless: their own scripts start them,
take Raziel, walk and turn him, turn his head toward what he looks at, play his clips, move the
camera, fade and shake the picture, speak, and then give him back
([notes](notes/live-scenes.md)).

The other characters act too: Kain, the bosses and the enemies take their places, walk where the
scene sends them, turn, play their clips, appear and disappear. `--scene <N>` opens a level at
one of its scenes. The window writes subtitles; `--lang ES` chooses the language of voices and
text (`EN`, `ES`, `FR`, `DE`, `IT`, `PT`, `RU`, `JA`, `CN`), and `--no-subtitles` hides them.

`--cutscene <TOKEN>` still plays one scene by name, with subtitles
([camera](notes/cutscene-script-camera.md), [voices](notes/cutscene-script-voice.md),
[clips](notes/cutscene-script-animation.md)).

Kain in `chrono1` has his own fight, and the last scene leads to the verse, the credits and the
title ([notes](notes/kain.md), [the end](notes/ending.md)).

## Sound, music, effects, health on screen, menus

The voices of the scenes and the sound effects play in the window: steps and blows of every
clip, objects and places of each level, and what the scripts ask for, with distance and side,
the weapons when they fall, are thrown or hit something, the crackle of a burning torch, the hum
of the powers of the glyphs, of the bolts that he gathers and of a slide down a slope, and the
sounds the code plays when a blow lands and when Raziel shifts realm or is thrown to the
spectral one ([notes](notes/sounds.md)).

`--mute` turns them off. The music plays too: the window plays each level's track as the
original does, through its sequence driver and a copy of the PlayStation sound chip with its
reverb, bridges one track into the next and fades to the other realm's version on a shift
([notes](notes/music.md)). The level's flags and the scripts' modifiers set the music's
variables.

Missing: the other sounds of the code (gliding, souls, monster voices when stunned or burning),
the sound effects' reverb, the music variables that two of Raziel's mode bits set.

Raziel's health (a spiral, round in the material realm and with corners in the spectral one,
[notes](notes/player-health.md)), the compass ([notes](notes/compass.md)) the mark over what he
can use ([notes](notes/advice.md)) and the letters of the advice and the subtitles are the
original's.

The title, the main menu, the pause (`Esc`) and the options (volumes, language, subtitles,
hints, day and night, camera) are the original's, with its pictures, letters, fades and the
faces that open their eyes ([notes](notes/menus.md)). `--music` renders one track to a WAV.
