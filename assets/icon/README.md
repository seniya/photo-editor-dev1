# Studio icon assets

`icon.png` is the original artwork. `icon-window.png` (256×256) is embedded in
the studio window, and `studio.ico` (16–256 px) is embedded in the Windows EXE.
The installer shortcut and installed-app entry use that EXE icon.

To regenerate the derived files after changing `icon.png`, run this from the
repository root with Pillow installed:

```bash
python3 - <<'PY'
from PIL import Image

source = Image.open('assets/icon/icon.png').convert('RGBA')
source.resize((256, 256), Image.Resampling.LANCZOS).save('assets/icon/icon-window.png', optimize=True)
source.save('assets/icon/studio.ico', format='ICO', sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
PY
```
