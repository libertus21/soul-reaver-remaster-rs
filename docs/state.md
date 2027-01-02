# How much of the game is done

The list behind the percentages of the [README](../README.md). It covers Soul Reaver 1.
Each line is one thing that the original does.

| Mark | Meaning |
|---|---|
| `[x]` | **1:1**: the rule was read from the game and its numbers are the same |
| `[~]` | **works, with differences**: a part is missing, simpler, or our own |
| `[ ]` | **missing** |

- **Playable** = (`[x]` + half of `[~]`) / all lines.
- **1:1** = `[x]` / all lines.

It is an estimate: every line counts the same, big or small, and a line that nobody has
found yet is not here. "1:1" means that the rule was read, not that the two games were
compared side by side: that was done for few things. What differs is under *Limits* in
each note.

After a change here, write the table of the README again:

```text
python -B tools/py/progress.py --write
```

## World and levels

- [x] The 373 levels of the archive open, with rooms, textures and models ([notes](level-format.md))
- [x] The cut levels and those of the 1998 demo open too ([notes](notes/loose-levels.md))
- [x] The levels around Raziel are loaded, alive and visible ([notes](notes/unit-doorways.md))
- [x] Doorways join 369 of the 373 levels from the first one
- [x] Parts of a level that hide, show, open and move ([notes](notes/terrain-groups.md))
- [x] Vertices that move: water, torchlight, beams of light ([notes](notes/vmo-table.md))
- [~] Rooms are solid: Raziel is one simple shape, and in 2 levels of 326 a random walk falls out ([notes](notes/engine-collision.md))
- [~] Flooding and draining rooms ([notes](notes/water.md))

## Realms

- [x] The world deforms between the material and the spectral realm ([notes](notes/realm-morph.md))
- [x] Colour, light and fog of each realm
- [x] Things that are only there in one realm come and go bit by bit
- [x] The rules to go and to come back: health, portals ([notes](notes/player-health.md))
- [x] Doors, lifts and bridges of the material realm stand still in the spectral one

## Raziel's movement

- [x] Walking, running, sneaking, turning and falling off an edge, by key or stick ([notes](notes/player-physics.md))
- [x] Jump, high jump and running jump
- [x] Gliding, and rising air
- [x] Sliding down steep ground, with his gestures
- [x] Hanging from ledges and pulling himself up ([notes](notes/ledges.md))
- [x] Climbing walls, and over their top ([notes](notes/wall-climbing.md))
- [x] Swimming, diving and darting out of the water, and what he throws and sucks there ([notes](notes/swimming.md))
- [x] Pushing, pulling, shoving and rolling blocks ([notes](notes/push-blocks.md))
- [x] Going through bars in the spectral realm ([notes](notes/bars.md))
- [x] Looking round from his shoulder and aiming by hand ([notes](notes/look.md))
- [x] The camera behind him, how it keeps off walls, and the button that puts it behind him ([notes](notes/follow-camera.md))

## Animation

- [x] The clips of Raziel and of every monster, with their blending and clock ([notes](notes/raziel-animation.md))
- [x] The events of a clip: steps, blows, sparks ([notes](notes/sra-anim-list.md))
- [x] The head and the body turn to what he looks at
- [x] Idle clips chosen by weight ([notes](notes/monster-animation.md))
- [~] Every clip that he plays while he carries, aims and swims

## Combat and weapons

- [x] Claw combos, standing and running ([notes](notes/player-combat.md))
- [x] Blows that land where the body of the monster is as it moves ([notes](notes/monster-combat.md))
- [x] Health, damage and the pause after a blow ([notes](notes/player-health.md))
- [x] Raziel reels from a blow, and it ends what he was doing ([notes](notes/player-health.md))
- [x] Facing an enemy: the stance, stepping around it, dodging and lunging ([notes](notes/facing-an-enemy.md))
- [x] Picking up, using, throwing and letting go of weapons ([notes](notes/weapons.md))
- [x] His arms hold what he has in his hand when he stands, walks, jumps and crouches ([notes](notes/raziel-animation.md)). Crouched, the attack button lays it down
- [x] Impaling, burning, drowning and the sun ([notes](notes/vampire-deaths.md))
- [x] Lifting a stunned monster and throwing it ([notes](notes/vampire-grab.md))
- [x] Weapons in walls, urns that break
- [x] Fires that light torches, and water that puts them out
- [x] Finishing with the Soul Reaver, and the body in pieces ([notes](notes/soul-reaver.md))
- [x] The Soul Reaver: its blows, trail, fire and conditions ([notes](notes/soul-reaver.md))
- [x] The force bolt ([notes](notes/force.md))
- [x] The failed blow of the Soul Reaver, a staff or a torch on a strong vampire ([notes](notes/soul-reaver.md))

## Monsters

- [x] Seeing, hearing and feeling Raziel near ([notes](notes/monster-perception.md))
- [x] Chasing, circling, dodging and attacking ([notes](notes/monster-combat.md))
- [x] A blow that lands only where the claw or the weapon touches ([notes](notes/monster-combat.md))
- [x] Monsters that call their kind, and sluagh that are only brave in company ([notes](notes/monster-combat.md))
- [x] Monsters of a kind that attack in turns, make room and do not walk through one another, nor through Raziel, whom their bodies push ([notes](notes/monster-combat.md))
- [x] Hunters, villagers and vampires that take one another for enemies: they chase, fight and flee ([notes](notes/monster-perception.md))
- [x] Blows, flames and shots that hurt any monster they touch ([notes](notes/monster-combat.md))
- [x] Vampires that a wraith has taken drink from Raziel ([notes](notes/monster-combat.md))
- [x] Wraiths that enter the body of a dead vampire, and drowned ones that rise when the water goes ([notes](notes/weapons.md))
- [x] Adult vampires with their own body, and each kind with its own size ([notes](notes/monster-params.md))
- [x] Being thrown back, stunned, healing and dying
- [x] Finding a way round what is between ([notes](notes/path-planner.md))
- [x] Shots from far: arrows, bolts, knives, flames ([notes](notes/monster-combat.md))
- [x] Humans leave Raziel alone until he strikes them
- [x] Sluagh and wraiths in the spectral realm, and the energy that they leave ([notes](notes/monster-combat.md))
- [x] Weapons in the hands of humans, which fall when they die
- [x] The special attacks of some kinds: sluagh and wraiths eat souls, and a wraith flies and swoops ([notes](notes/monster-combat.md))
- [x] Humans that kneel to Raziel while he is their friend, and villagers that cower before an enemy ([notes](notes/monster-combat.md))
- [x] What a monster does before it notices him: rests, walks about, rounds by marks ([notes](notes/monster-wander.md))
- [x] Monsters that keep off ground that hurts them, stop at a deep edge and go down a lower one ([notes](notes/monster-wander.md))
- [x] Ambushes: they wait, and spring when he is near ([notes](notes/monster-ambush.md))
- [x] Skinners that go under the ground ([notes](notes/monster-burrow.md))
- [x] Monsters hidden in eggs and mounds ([notes](notes/monster-lurk.md))
- [x] Vampires that hold on to a wall, climb it and leap at him ([notes](notes/monster-cling.md))
- [x] Vampires that swim after him and bite ([notes](notes/monster-swim.md))
- [x] Vampires that climb to the ceiling ([notes](notes/monster-cling.md)), and that leap out of the water and into it ([notes](notes/monster-swim.md))

## Bosses

- [x] Melchiah, and going through bars ([notes](notes/melchiah.md))
- [x] Kain at the Pillars, and the Soul Reaver ([notes](notes/kain.md))
- [x] Kain in `chrono1`, the last fight ([notes](notes/kain.md))
- [x] Zephon, and climbing ([notes](notes/zephon.md))
- [x] Rahab, and swimming ([notes](notes/rahab.md))
- [x] Dumah, his furnace, and constricting ([notes](notes/dumah.md))
- [x] The end of the game after the last scene: the verse, the credits and the title ([notes](notes/ending.md))

## Souls, glyphs and abilities

- [x] Souls rise, stroll, keep away from Raziel, go back to a body that gets up, and fly to him as he drinks them ([notes](notes/souls.md))
- [x] The ring of the glyphs and their energy ([notes](notes/glyphs.md))
- [x] The powers of the glyphs, with their cost, wave, light and shortcuts ([notes](notes/glyphs.md))
- [x] Abilities given by the levels, and kept ([notes](notes/abilities.md))
- [x] Constricting: one lap at a run stuns, two turn a dial ([notes](notes/constrict.md))
- [x] The objects that give health
- [x] Sucking the soul of a human that is alive ([notes](notes/souls.md))

## Doors, machines and puzzles

- [x] Doors, gates, hatches, levers, cranks and valves ([notes](notes/physical-objects.md))
- [x] Lifts, bridges and pistons that carry him ([notes](notes/object-paths.md))
- [x] Bells, windows and doors that break ([notes](notes/struck-things.md))
- [x] The scripts of the levels: all they order and ask, but for the films, which have their own line ([notes](notes/event-runtime.md))
- [x] The tutorial, `under1` to `train9`, can be passed ([notes](notes/new-game-path.md))
- [x] Looking through a warp gate and walking to another ([notes](notes/warp-level-selection.md))
- [x] The puzzles of the glyphs: fire, sound, force, water, stone and sunlight, each in one go ([notes](notes/glyphs.md))
- [x] The puzzles of the machine rooms, in one go ([notes](notes/gas-and-steam-rooms.md))
- [x] The other puzzles, checked one by one, room by room ([notes](notes/puzzles.md))
- [ ] The whole game, played from the start to the end

## Scenes and voices

- [x] The 156 scenes of the levels run from their own scripts ([notes](notes/live-scenes.md))
- [x] Cameras, fades and shaking of the scenes
- [x] The voices, in every language of the installation
- [~] Subtitles: the text is the original's, their place is ours
- [ ] The films: intro, logos and ending

## Effects and light

- [x] Fire, smoke, sparks, streaks, glows, rings, bolts and flashes ([notes](notes/particles.md))
- [x] Blood, and the marks of blows and fire on the skin
- [x] The trails of light of his blows
- [x] Faces are drawn from their front only ([notes](notes/engine-render.md))
- [x] Glass, water and light that are seen through ([notes](notes/transparent-faces.md))
- [~] Light on Raziel, the monsters and the objects ([notes](notes/object-lighting.md))
- [x] The shadow under Raziel and the monsters ([notes](notes/shadows.md))
- [x] The flickering light of a torch ([notes](notes/torch-light.md))
- [x] Night, dawn, day and dusk ([notes](notes/daytime.md))
- [x] Snow, rain and fog ([notes](notes/weather.md))
- [x] Drops, bubbles and rings on the water ([notes](notes/water.md))
- [x] The picture turns and burns out when he dies ([notes](notes/player-health.md))
- [x] Bodies, gates and urns that break into pieces ([notes](notes/weapons.md))
- [x] The parts of a level that move or change colour ([notes](notes/vmo-table.md))
- [x] The spiral that covers a warp gate while its room changes ([notes](notes/warp-level-selection.md))
- [x] Textures that move on objects, such as fountains and that spiral ([notes](notes/object-textures.md))
- [x] Textures that move in rooms: the whirlpool where the game begins, waterfalls ([notes](notes/room-textures.md))
- [x] The light over the picture while the glyphs open ([notes](notes/glyphs.md))

## Sound and music

- [x] The music of each level and realm, with the original's driver and reverb ([notes](notes/music.md))
- [~] The music that follows the danger
- [x] Steps, blows, objects and places ([notes](notes/sounds.md))
- [~] The sounds that the code plays: gliding, souls and some voices are missing
- [ ] The reverb of the sound effects

## Screen, menus and saving

- [x] The health spiral ([notes](notes/player-health.md))
- [x] The compass ([notes](notes/compass.md))
- [x] The advice, with the keys that you chose ([notes](notes/advice.md))
- [x] The title, the main menu, the pause and the options ([notes](notes/menus.md))
- [~] Saving and loading, in 32 places ([notes](notes/saved-games.md))
- [x] Keyboard, mouse and pad, which can be changed, and its shaking ([notes](notes/pad.md))
- [ ] The map
- [ ] The photo mode, and the switch between old and new graphics
