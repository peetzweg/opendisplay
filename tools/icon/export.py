#!/usr/bin/env python3
"""Renders tools/icon/icon.svg into every app icon and logo in the repository.

    python3 tools/icon/export.py

Needs rsvg-convert (brew install librsvg) and Pillow (pip install pillow).
Every size is rendered from the vector art, not scaled down from one PNG.

Shapes:
  grid       Apple's macOS grid: the art in an 824 px body on a 1024 canvas,
             with Apple's soft shadow (Mac apps, the website's logo)
  square     the art full bleed and opaque; iOS masks it itself
  squircle   the art clipped to a superellipse (n = 5), close to Apple's
             continuous corners (in-app logos, favicon, Windows, Android legacy)
  circle     Android's legacy round launcher icon
  adaptive   Android's adaptive foreground: the art in the middle 72 of 108 dp
             on white; the launcher masks it to its own shape
  mono       Android's themed (monochrome) layer: white lines, translucent faces

Variants: the Dev builds draw the faces grey, so they are easy to tell apart
from the release apps in the Dock and in System Settings.
"""
import io
import math
import os
import subprocess

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
ART = open(os.path.join(HERE, "icon.svg")).read()

DARK, LIGHT, INK = "#009BFF", "#6EDBFF", "#151515"
DEV = {DARK: "#787878", LIGHT: "#BFBFBF"}


def variant(name):
    svg = ART
    if name == "dev":
        for a, b in DEV.items():
            svg = svg.replace(a, b)
    elif name == "mono":
        svg = svg.replace('fill="#FFFFFF"', 'fill="none"').replace(INK, "#FFFFFF")
        for c in (DARK, LIGHT):
            svg = svg.replace(f'fill="{c}"', 'fill="#FFFFFF" fill-opacity="0.43"')
    return svg


def inner(svg):
    """The art's markup, to nest in a wrapper."""
    return svg.split(">", 1)[1].rsplit("</svg>", 1)[0]


def squircle(x0, y0, size, n=5, steps=360):
    pts = []
    for i in range(steps):
        t = 2 * math.pi * i / steps
        c, s = math.cos(t), math.sin(t)
        x = math.copysign(abs(c) ** (2 / n), c)
        y = math.copysign(abs(s) ** (2 / n), s)
        pts.append(f"{x0 + size / 2 * (1 + x):.2f} {y0 + size / 2 * (1 + y):.2f}")
    return "M" + "L".join(pts) + "Z"


def nest(art, x, y, size):
    return f'<svg x="{x}" y="{y}" width="{size}" height="{size}" viewBox="0 0 1024 1024">{inner(art)}</svg>'


def wrap(shape, art):
    """A 1024 x 1024 document (or a crop of one) holding the art in `shape`."""
    view, defs, body = "0 0 1024 1024", "", ""
    if shape in ("grid", "grid-crop"):
        body_path = squircle(100, 100, 824)
        defs = (f'<clipPath id="body"><path d="{body_path}"/></clipPath>'
                '<filter id="drop" x="-20%" y="-20%" width="140%" height="140%">'
                '<feGaussianBlur in="SourceAlpha" stdDeviation="12"/><feOffset dy="12"/>'
                '<feComponentTransfer><feFuncA type="linear" slope="0.3"/></feComponentTransfer>'
                '<feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge></filter>')
        body = (f'<g filter="url(#drop)"><path d="{body_path}" fill="#fff"/></g>'
                f'<g clip-path="url(#body)">{nest(art, 100, 100, 824)}</g>')
        if shape == "grid-crop":  # the body and its shadow, without the grid's margin
            view = "64 64 896 896"
    elif shape == "square":
        body = nest(art, 0, 0, 1024)
    elif shape in ("squircle", "circle"):
        clip = squircle(0, 0, 1024) if shape == "squircle" else "M512 0A512 512 0 1 1 512 1024A512 512 0 1 1 512 0Z"
        defs = f'<clipPath id="shape"><path d="{clip}"/></clipPath>'
        body = f'<g clip-path="url(#shape)">{nest(art, 0, 0, 1024)}</g>'
    elif shape == "adaptive":
        body = '<rect width="1024" height="1024" fill="#fff"/>' + nest(art, 1024 / 6, 1024 / 6, 1024 * 2 / 3)
    elif shape == "mono":
        body = nest(art, 1024 / 6, 1024 / 6, 1024 * 2 / 3)
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}" width="1024" height="1024">'
            f"<defs>{defs}</defs>{body}</svg>")


def render(shape, art, px, margin=0.0):
    """The PNG at px x px; margin leaves that fraction of transparent edge."""
    svg = wrap(shape, art)
    inner_px = round(px * (1 - 2 * margin))
    png = subprocess.run(["rsvg-convert", "-w", str(inner_px), "-h", str(inner_px)],
                         input=svg.encode(), capture_output=True, check=True).stdout
    im = Image.open(io.BytesIO(png)).convert("RGBA")
    if inner_px != px:
        canvas = Image.new("RGBA", (px, px), (0, 0, 0, 0))
        canvas.paste(im, ((px - inner_px) // 2, (px - inner_px) // 2))
        im = canvas
    return im


def save(im, rel, opaque=False):
    path = os.path.join(ROOT, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if opaque:  # App Store Connect rejects an icon with an alpha channel
        flat = Image.new("RGB", im.size, "white")
        flat.paste(im, mask=im.split()[3])
        im = flat
    im.save(path, optimize=True)
    print("wrote", rel)


def main():
    release, dev, mono = variant("release"), variant("dev"), variant("mono")

    # macOS: the sender and the receiver, release and Dev builds.
    for app in ("Mac", "MacReceiver"):
        for name, art in (("AppIcon", release), ("AppIcon-Dev", dev)):
            for px in (16, 32, 64, 128, 256, 512, 1024):
                save(render("grid", art, px), f"{app}/Assets.xcassets/{name}.appiconset/icon_{px}.png")

    # iOS and iPadOS: full bleed, opaque.
    ios = {"icon-1024": 1024, "icon_20@2x": 40, "icon_20@3x": 60, "icon_29@2x": 58, "icon_29@3x": 87,
           "icon_40@2x": 80, "icon_40@3x": 120, "icon_60@2x": 120, "icon_60@3x": 180,
           "ipad_20@1x": 20, "ipad_20@2x": 40, "ipad_29@1x": 29, "ipad_29@2x": 58, "ipad_40@1x": 40,
           "ipad_40@2x": 80, "ipad_76@1x": 76, "ipad_76@2x": 152, "ipad_83@2x": 167}
    for name, px in ios.items():
        save(render("square", release, px), f"iOS/Assets.xcassets/AppIcon.appiconset/{name}.png", opaque=True)
    save(render("squircle", release, 512), "iOS/Assets.xcassets/AppLogo.imageset/applogo.png")

    # Android.
    res = "Android/app/src/main/res"
    save(render("squircle", release, 512), f"{res}/drawable-nodpi/app_logo.png")
    save(render("square", release, 512), "fastlane/metadata/android/en-US/images/icon.png", opaque=True)
    for dpi, k in (("mdpi", 1), ("hdpi", 1.5), ("xhdpi", 2), ("xxhdpi", 3), ("xxxhdpi", 4)):
        legacy = round(48 * k)
        save(render("squircle", release, legacy, margin=1 / 48), f"{res}/mipmap-{dpi}/ic_launcher.png")
        save(render("circle", release, legacy, margin=1 / 48), f"{res}/mipmap-{dpi}/ic_launcher_round.png")
        save(render("adaptive", release, round(108 * k)), f"{res}/mipmap-{dpi}/ic_launcher_foreground.png")
        save(render("mono", mono, round(108 * k)), f"{res}/mipmap-{dpi}/ic_launcher_monochrome.png")

    # Windows: the receiver's idle screen logo and its window and tray icon,
    # and the sender's app icon (Explorer, the taskbar, its window). The
    # sender's tray symbols come from windows/sender/packaging/make_icons.ps1.
    save(render("squircle", release, 512), "windows/receiver/assets/logo.png")
    sizes = [(16, 16), (20, 20), (24, 24), (32, 32), (40, 40), (48, 48), (64, 64), (128, 128), (256, 256)]
    frames = [render("squircle", release, s) for s, _ in sizes[:-1]]
    for rel in ("windows/receiver/assets/logo.ico", "windows/sender/assets/app.ico"):
        render("squircle", release, 256).save(os.path.join(ROOT, rel), sizes=sizes, append_images=frames)
        print(f"wrote {rel}")

    # Website, docs and README (public/), and the Linux packages (icon-256).
    save(render("grid-crop", release, 486), "public/logo.png")
    save(render("squircle", release, 2048), "public/icon.png")
    save(render("squircle", release, 256), "public/icon-256.png")


if __name__ == "__main__":
    main()
