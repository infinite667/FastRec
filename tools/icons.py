"""Makes assets/icons/*.ttf: only the icons that FastRec shows, out of the
1,500 of the Phosphor fonts. Run it after naming a new icon in
src/ui_kit/icons.rs (a test tells when that was forgotten).

    pip install fonttools
    cargo fetch
    python tools/icons.py
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATE = next((Path.home() / ".cargo/registry/src").glob("*/egui-phosphor-0.7*"))

sources = "\n".join(p.read_text(encoding="utf-8") for p in (ROOT / "src").rglob("*.rs"))
lines = set(re.findall(r'"line:\\u\{([0-9A-F]+)\}"', sources))

for name, words, extra in [("Fill", "glyph|fill", set()), ("Bold", "bold", lines)]:
    codes = dict(re.findall(r'pub const (\w+): &str = "\\u\{([0-9A-Fa-f]+)\}"',
                            (CRATE / f"src/variants/{name.lower()}.rs").read_text(encoding="utf-8")))
    used = {codes[icon] for icon in re.findall(rf"\b(?:{words})::([A-Z][A-Z0-9_]*)\b", sources) if icon in codes} | extra
    out = ROOT / "assets/icons" / f"{name.lower()}.ttf"
    out.parent.mkdir(exist_ok=True)
    subprocess.run([sys.executable, "-m", "fontTools.subset", str(CRATE / f"res/Phosphor-{name}.ttf"),
                    f"--unicodes={','.join(sorted(used))}", "--name-IDs=*", "--layout-features=",
                    "--notdef-outline", f"--output-file={out}"], check=True)
    print(f"{out.relative_to(ROOT)}: {len(used)} icons, {out.stat().st_size:,} bytes")
