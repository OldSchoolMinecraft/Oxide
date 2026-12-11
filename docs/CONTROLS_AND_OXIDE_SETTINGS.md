# Controls and Oxide Settings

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
