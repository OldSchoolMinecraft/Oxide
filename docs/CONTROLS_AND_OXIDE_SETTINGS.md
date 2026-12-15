# Controls and Oxide Settings

## Render distance and singleplayer loading

Choose **Render Distance** in **Video Settings** or **Performance**, or press
**F** in game. The choices are 2, 4, 8, 12, 16, 20, 24, 28 and 32 chunks.
The default is 16 chunks. The old Far, Normal, Short and Tiny settings still
load as 16, 8, 4 and 2 chunks.

For the full distance in singleplayer, leave **Local Chunks** on **Auto** in
**Performance**. Auto keeps up to two extra chunks around the view as you move
so turning back is cheaper. Low, Medium and High cap loading at 9, 11 and 13
chunks. Short views still load the nearby area needed for block ticks.
Multiplayer terrain availability depends on the server.

With **Distant Lands** active, the mod controls the terrain beyond 16 chunks.
Render Distance adjusts the fog up to the mod's full range at 16 chunks.
Disable the mod to use the extended full-detail distances.

At 32 chunks you can see up to 512 blocks away. Distant terrain fills in
progressively after you join. Longer views need more memory, graphics memory
and disk space for newly explored terrain. Reduce the distance first if the
game slows down. Raising it leaves the random block tick radius at 9 chunks
and keeps entities and tile entities within the original simulation area.

## Mouse sensitivity

Open **Options** from the title or pause menu to adjust **Sensitivity**. The
slider defaults to **100%**. Its endpoints display **\*yawn\*** and
**HYPERSPEED!!!**. Other positions display the slider value multiplied by 200
and truncated to a whole percentage.

Click anywhere on the 150 × 20 slider to set its value. The 8-pixel handle has
142 logical pixels of travel. While held, the pointer controls the value even
outside the slider, clamping at either end. The stored value retains the
slider's floating-point precision. Mouse look uses that value with Beta's
single-precision cubic multiplier `(value × 0.6 + 0.2)³ × 8`.

**Done**, **Video Settings**, **Controls**, and other actions that save options
persist the new value. Releasing the slider ends the drag. Escape closes the
screen and keeps the in-memory value until the next options save. Existing
Oxide settings saved as whole percentages still load.

Reference behaviour was checked against the Beta 1.7.3 client JAR with SHA-1
`43db9b498cb67058d2e12d394e6507722e71bb45`. The relevant classes are
`GuiSlider`, `GuiButton`, `GuiOptions`, `GameSettings` and `EntityRenderer`.
The English endpoint labels come from `lang/en_US.lang`.
