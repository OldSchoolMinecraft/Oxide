# Controls and Oxide Settings

## Render distance and full detail

Choose **Render Distance** in **Video Settings** or **Performance**, or press **F** in
game. Singleplayer and servers each have their own, and both are saved.

On a server the choices are Beta 1.7.3's own: Far, Normal, Short and Tiny, which are 16, 8,
4 and 2 chunks. You can also set it before you join, in **Multiplayer Settings**.

In singleplayer the choices are 2, 4, 8, 12, 16, 20, 24, 28, 32, 48, 64, 96 and 128 chunks. The
default is 16 chunks. The old Far, Normal, Short and Tiny settings still load as 16, 8, 4
and 2 chunks.

In a singleplayer Overworld, only the chunks nearest you are loaded and drawn in full. The
rest of the view is the same land drawn more simply, for far less work. These options are
under **Performance > Distance & Detail...**:

- **Distant Land** switches that simpler land on or off. With it off, every chunk of the view
  is loaded and drawn in full, and the longest view is 32 chunks. Nothing changes shape as
  you fly, but it costs far more FPS and memory. A longer Render Distance comes back when
  you switch it on again.
- **Full Detail** says how many chunks are drawn in full: Auto (12), 8, 12, 16, 20, 24 or 32.
  Raise it if you notice the land changing as you fly. With 32, a view of 32 chunks is drawn
  in full to its edge.
- **Land Detail** says how far off the simpler land stays fine. Auto goes by the size of your
  window, and already draws a view of 32 chunks block by block, so High and Ultra only
  change longer views. At 128 chunks Ultra needs about 1 GB of graphics memory for the land,
  where Auto needs about 300 MB. Low is for slower graphics cards.
- **Entity Distance** says how far off mobs, dropped items and other entities are drawn, on
  servers too. Beta's own rule goes by size: a chicken is hidden at 21 blocks, a pig at 58.
  1.5x to 4x draws them that many times further, as far as the chunks and the server's own
  limits go.
- **Local Chunks** is described below.

The simpler land has the same blocks, colours, textures, trees, water and light. Detail
falls only where a block is too small on your screen to be told apart, and zooming in
brings it back for what you look at. Far fences, glass, rails, signs and the like are left
out, and so are mobs. What you build is there, also after you leave and come back.

Land you have not been to is first an estimate from the world's seed, and is then
generated in the background, nearest first. This never changes your world: nothing is
written to its save. What has been worked out is kept under `lod` in Oxide's data folder.
You can delete that folder, and it is made again.

In the Nether and in the browser the view ends at 32 chunks and all of it is chunks. So it
is on a server, as far as its setting and what the server sends go.

**Local Chunks** limits how many chunks are loaded. Leave it on **Auto** unless you need to
save memory. Low, Medium and High cap loading at 9, 11 and 13 chunks. Random block ticks,
mobs and tile entities reach as far as they always did, whatever these settings are.

The Distant Lands mod is no longer needed. If it is still installed it does nothing.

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
