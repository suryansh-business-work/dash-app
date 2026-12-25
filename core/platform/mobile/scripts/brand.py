#!/usr/bin/env python3
"""Makes this checkout one app: reads what the Mobile Apps portal wants (its JSON) and the icon, writes the icon where Android
and Xcode look for it, and prints the build's settings as lines for GITHUB_ENV.

    python3 scripts/brand.py work.json icon.png
"""
import json
import re
import sys
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent.parent
ANDROID = HERE / "composeApp/src/androidMain/res"
IOS = HERE / "iosApp/iosApp/Assets.xcassets/AppIcon.appiconset"
# An Android icon is 108 units wide, of which phones show the 72 in the middle.
CANVAS, SHOWN = 432, 288

SHAPES = {
    "APP_ID": r"[A-Za-z][A-Za-z0-9_-]*(\.[A-Za-z][A-Za-z0-9_-]*)+",
    "APP_KIND": r"[a-z-]{2,30}",
    "APP_ORG": r"[a-z0-9][a-z0-9-]{0,62}",
    "APP_CODE": r"[A-Za-z0-9]{0,40}",
    "APP_COLOR": r"(#[0-9a-fA-F]{6})?",
    "APP_SCHEME": r"dashapp-[a-z0-9-]{1,110}",
    "APP_LINK_HOST": r"([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+)?",
    "APP_VERSION_NAME": r"\d{1,4}(\.\d{1,4}){1,2}",
    "APP_BUILD_NUMBER": r"[1-9]\d{0,8}",
    # A name goes through files and command lines: no line breaks, quotes, backslashes or dollar signs.
    "APP_NAME": r"[^\x00-\x1f\"'\\$`<>&]{1,40}",
}


def settings(work):
    app = work["app"]
    values = {
        "APP_ID": work["id"],
        "APP_KIND": app["kind"],
        "APP_ORG": app["org"],
        "APP_CODE": app["code"],
        "APP_COLOR": app.get("color") or "",
        "APP_SCHEME": app.get("scheme") or f"dashapp-{app['org']}-{app['code']}".lower(),
        "APP_LINK_HOST": app.get("linkHost") or "",
        "APP_VERSION_NAME": work["version"],
        "APP_BUILD_NUMBER": str(int(work["number"])),
        "APP_NAME": re.sub(r"\s+", " ", re.sub(r"[\"'\\$`<>&]", " ", app["name"])).strip(),
    }
    for key, value in values.items():
        if not re.fullmatch(SHAPES[key], value):
            raise SystemExit(f"{key} is not usable: {value!r}")
    return values


def icons(path):
    icon = Image.open(path).convert("RGBA")
    if icon.width != icon.height or icon.width < 192:
        raise SystemExit("The icon must be a square picture of at least 192 pixels; 1024 is best.")
    # What is see-through takes the colour of the top left corner, or white.
    corner = icon.getpixel((0, 0))
    ground = corner[:3] if corner[3] == 255 else (255, 255, 255)
    solid = Image.new("RGBA", icon.size, (*ground, 255))
    solid.alpha_composite(icon)
    solid = solid.convert("RGB")
    solid.resize((1024, 1024), Image.LANCZOS).save(IOS / "icon.png")
    contents = json.loads((IOS / "Contents.json").read_text())
    contents["images"][0]["filename"] = "icon.png"
    (IOS / "Contents.json").write_text(json.dumps(contents, indent=2))
    canvas = Image.new("RGB", (CANVAS, CANVAS), ground)
    canvas.paste(solid.resize((SHOWN, SHOWN), Image.LANCZOS), ((CANVAS - SHOWN) // 2,) * 2)
    folder = ANDROID / "drawable-nodpi"
    folder.mkdir(exist_ok=True)
    canvas.save(folder / "ic_pixel_cloud.png")
    (ANDROID / "drawable/ic_pixel_cloud.xml").unlink(missing_ok=True)


if __name__ == "__main__":
    lines = settings(json.loads(Path(sys.argv[1]).read_text()))
    icons(sys.argv[2])
    print("\n".join(f"{key}={value}" for key, value in lines.items()))
