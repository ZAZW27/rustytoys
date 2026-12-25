# Processes the Rust-themed main app icon (RustyToys.png + RustyToys.ico)
# and slices the 13 Windows 11 Fluent utility icons cleanly into assets\icons\*.png.
param(
    [Parameter(Mandatory=$true)][string]$MainIconSrc,
    [Parameter(Mandatory=$true)][string]$SheetSrc,
    [string]$OutDir = ""
)

$ErrorActionPreference = "Stop"
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path (Split-Path -Parent $PSScriptRoot) "assets\icons"
}
Add-Type -AssemblyName System.Drawing

$csharp = @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;

public static class IconProcessor {
    public static void ProcessMainRustIcon(string srcPath, string outPng, string outIco) {
        using (var srcBmp = new Bitmap(srcPath)) {
            int w = srcBmp.Width;
            int h = srcBmp.Height;
            var rgba = LoadArgb(srcBmp);

            // Corner flood-fill pure white background (#FFFFFF + JPEG halo near white)
            var visited = new bool[w * h];
            var q = new Queue<int>();
            int[] seeds = new int[] { 0, w - 1, (h - 1) * w, h * w - 1, w / 2, (h - 1) * w + w / 2 };
            foreach (int s in seeds) {
                if (!visited[s]) { visited[s] = true; q.Enqueue(s); }
            }

            while (q.Count > 0) {
                int idx = q.Dequeue();
                int x = idx % w;
                int y = idx / w;
                int b = rgba[idx * 4 + 0];
                int g = rgba[idx * 4 + 1];
                int r = rgba[idx * 4 + 2];
                int mn = Math.Min(r, Math.Min(g, b));
                int mx = Math.Max(r, Math.Max(g, b));
                bool isWhiteBg = (mn >= 216 && (mx - mn) <= 24);
                if (!isWhiteBg) continue;

                rgba[idx * 4 + 3] = 0;

                if (x > 0 && !visited[idx - 1]) { visited[idx - 1] = true; q.Enqueue(idx - 1); }
                if (x + 1 < w && !visited[idx + 1]) { visited[idx + 1] = true; q.Enqueue(idx + 1); }
                if (y > 0 && !visited[idx - w]) { visited[idx - w] = true; q.Enqueue(idx - w); }
                if (y + 1 < h && !visited[idx + w]) { visited[idx + w] = true; q.Enqueue(idx + w); }
            }

            // Feather 1px neutral white anti-aliased fringe touching transparent exterior
            var alphaCopy = new byte[w * h];
            for (int i = 0; i < w * h; i++) alphaCopy[i] = rgba[i * 4 + 3];
            for (int y = 1; y < h - 1; y++) {
                for (int x = 1; x < w - 1; x++) {
                    int idx = y * w + x;
                    if (alphaCopy[idx] == 0) continue;
                    bool touchesZero = alphaCopy[idx - 1] == 0 || alphaCopy[idx + 1] == 0 || alphaCopy[idx - w] == 0 || alphaCopy[idx + w] == 0;
                    if (touchesZero) {
                        int b = rgba[idx * 4 + 0], g = rgba[idx * 4 + 1], r = rgba[idx * 4 + 2];
                        int mn = Math.Min(r, Math.Min(g, b));
                        int mx = Math.Max(r, Math.Max(g, b));
                        if (mn >= 175 && (mx - mn) <= 38) {
                            int a = Math.Max(0, Math.Min(255, (242 - mn) * 255 / 67));
                            rgba[idx * 4 + 3] = (byte)a;
                        }
                    }
                }
            }

            Despeckle(rgba, w, h, 120);

            using (var clean = SaveArgb(rgba, w, h)) {
                Rectangle bbox = FindOpaqueBounds(rgba, w, h);
                using (var icon128 = RenderCenteredSquare(clean, bbox, 128, 0.90f)) {
                    icon128.Save(outPng, ImageFormat.Png);
                }
                int[] sizes = new int[] { 16, 32, 48, 64, 256 };
                var pngFrames = new List<byte[]>();
                foreach (int sz in sizes) {
                    using (var bmpSz = RenderCenteredSquare(clean, bbox, sz, 0.92f))
                    using (var ms = new MemoryStream()) {
                        bmpSz.Save(ms, ImageFormat.Png);
                        pngFrames.Add(ms.ToArray());
                    }
                }
                WriteIco(outIco, sizes, pngFrames);
            }
        }
    }

    public static void SliceSheetIcons(string sheetPath, string outDir) {
        using (var sheet = new Bitmap(sheetPath)) {
            int[] colX = new int[] { 112, 308, 506, 703 };
            int[] rowY0 = new int[] { 112, 348, 586, 824 };
            int[] rowY1 = new int[] { 268, 505, 744, 970 }; // Strictly above caption bars, full headroom!
            int halfW = 82;

            string[] names = new string[] {
                null,
                "ColorPicker.png",
                "AlwaysOnTop.png",
                "FindMyMouse.png",
                "MouseHighlighter.png",
                "TextExtractor.png",
                "FileLocksmith.png",
                "ImageResizer.png",
                "PowerRename.png",
                "ScreenRuler.png",
                "Awake.png",
                "LightSwitch.png",
                "ShortcutGuide.png",
                "PastePlain.png"
            };

            for (int i = 1; i < names.Length; i++) {
                int c = i % 4;
                int r = i / 4;
                int cx = colX[c];
                int x0 = Math.Max(0, cx - halfW);
                int y0 = rowY0[r];
                int cw = Math.Min(sheet.Width - x0, halfW * 2);
                int ch = Math.Min(sheet.Height - y0, rowY1[r] - rowY0[r]);

                using (var tile = new Bitmap(cw, ch, PixelFormat.Format32bppArgb)) {
                    using (var g = Graphics.FromImage(tile)) {
                        g.DrawImage(sheet, new Rectangle(0, 0, cw, ch), new Rectangle(x0, y0, cw, ch), GraphicsUnit.Pixel);
                    }
                    var rgba = LoadArgb(tile);

                    var visited = new bool[cw * ch];
                    var q = new Queue<int>();
                    for (int bx = 0; bx < cw; bx++) {
                        visited[bx] = true; q.Enqueue(bx);
                        int bot = (ch - 1) * cw + bx;
                        visited[bot] = true; q.Enqueue(bot);
                    }
                    for (int by = 1; by < ch - 1; by++) {
                        int lft = by * cw;
                        int rgt = by * cw + (cw - 1);
                        visited[lft] = true; q.Enqueue(lft);
                        visited[rgt] = true; q.Enqueue(rgt);
                    }

                    while (q.Count > 0) {
                        int idx = q.Dequeue();
                        int x = idx % cw;
                        int y = idx / cw;
                        int b = rgba[idx * 4 + 0];
                        int g = rgba[idx * 4 + 1];
                        int red = rgba[idx * 4 + 2];
                        int mn = Math.Min(red, Math.Min(g, b));
                        int mx = Math.Max(red, Math.Max(g, b));
                        int sat = mx - mn;

                        // Neutral dark card background & dark ambient shadow (plus very dark colored anti-alias fringe mx <= 48)
                        bool isDarkBg = (mx <= 60 && sat <= 20) || (mx <= 46 && sat <= 36);
                        if (!isDarkBg) continue;

                        rgba[idx * 4 + 3] = 0;

                        if (x > 0 && !visited[idx - 1]) { visited[idx - 1] = true; q.Enqueue(idx - 1); }
                        if (x + 1 < cw && !visited[idx + 1]) { visited[idx + 1] = true; q.Enqueue(idx + 1); }
                        if (y > 0 && !visited[idx - cw]) { visited[idx - cw] = true; q.Enqueue(idx - cw); }
                        if (y + 1 < ch && !visited[idx + cw]) { visited[idx + cw] = true; q.Enqueue(idx + cw); }
                    }

                    Despeckle(rgba, cw, ch, 70);

                    // Un-matte #1E1E1E (RGB 30,30,30) from 1-2px outer anti-aliased boundary pixels
                    for (int pass = 0; pass < 2; pass++) {
                        var alphaCopy = new byte[cw * ch];
                        for (int k = 0; k < cw * ch; k++) alphaCopy[k] = rgba[k * 4 + 3];
                        for (int y = 1; y < ch - 1; y++) {
                            for (int x = 1; x < cw - 1; x++) {
                                int idx = y * cw + x;
                                if (alphaCopy[idx] == 0) continue;
                                bool touchesClear = alphaCopy[idx - 1] < 32 || alphaCopy[idx + 1] < 32 || alphaCopy[idx - cw] < 32 || alphaCopy[idx + cw] < 32;
                                if (touchesClear) {
                                    int b = rgba[idx * 4 + 0], g = rgba[idx * 4 + 1], red = rgba[idx * 4 + 2];
                                    int mx = Math.Max(red, Math.Max(g, b));
                                    if (mx < 130) {
                                        float a = Math.Max(0.0f, Math.Min(1.0f, (mx - 32.0f) / 98.0f));
                                        if (a <= 0.08f) {
                                            rgba[idx * 4 + 3] = 0;
                                        } else {
                                            float inv = 1.0f - a;
                                            int nr = (int)Math.Max(0, Math.Min(255, (red - 30.0f * inv) / a));
                                            int ng = (int)Math.Max(0, Math.Min(255, (g - 30.0f * inv) / a));
                                            int nb = (int)Math.Max(0, Math.Min(255, (b - 30.0f * inv) / a));
                                            rgba[idx * 4 + 0] = (byte)nb;
                                            rgba[idx * 4 + 1] = (byte)ng;
                                            rgba[idx * 4 + 2] = (byte)nr;
                                            rgba[idx * 4 + 3] = (byte)Math.Min(alphaCopy[idx], (int)(a * 255.0f));
                                        }
                                    }
                                }
                            }
                        }
                    }

                    Despeckle(rgba, cw, ch, 50);

                    Rectangle bbox = FindOpaqueBounds(rgba, cw, ch);
                    using (var clean = SaveArgb(rgba, cw, ch))
                    using (var outBmp = RenderCenteredSquare(clean, bbox, 128, 0.84f)) {
                        outBmp.Save(Path.Combine(outDir, names[i]), ImageFormat.Png);
                    }
                }
            }
        }
    }

    private static void Despeckle(byte[] rgba, int w, int h, int minArea) {
        var seen = new bool[w * h];
        var comp = new List<int>();
        var q = new Queue<int>();
        for (int i = 0; i < w * h; i++) {
            if (seen[i] || rgba[i * 4 + 3] <= 12) continue;
            comp.Clear();
            seen[i] = true;
            q.Enqueue(i);
            while (q.Count > 0) {
                int cur = q.Dequeue();
                comp.Add(cur);
                int x = cur % w;
                int y = cur / w;
                for (int dy = -1; dy <= 1; dy++) {
                    for (int dx = -1; dx <= 1; dx++) {
                        if (dx == 0 && dy == 0) continue;
                        int nx = x + dx, ny = y + dy;
                        if (nx >= 0 && nx < w && ny >= 0 && ny < h) {
                            int ni = ny * w + nx;
                            if (!seen[ni] && rgba[ni * 4 + 3] > 12) {
                                seen[ni] = true;
                                q.Enqueue(ni);
                            }
                        }
                    }
                }
            }
            if (comp.Count < minArea) {
                foreach (int idx in comp) rgba[idx * 4 + 3] = 0;
            }
        }
    }

    private static Rectangle FindOpaqueBounds(byte[] rgba, int w, int h) {
        int minX = w, minY = h, maxX = 0, maxY = 0;
        for (int y = 0; y < h; y++) {
            for (int x = 0; x < w; x++) {
                if (rgba[(y * w + x) * 4 + 3] > 24) {
                    if (x < minX) minX = x;
                    if (x > maxX) maxX = x;
                    if (y < minY) minY = y;
                    if (y > maxY) maxY = y;
                }
            }
        }
        if (maxX < minX || maxY < minY) return new Rectangle(0, 0, w, h);
        return new Rectangle(minX, minY, maxX - minX + 1, maxY - minY + 1);
    }

    private static Bitmap RenderCenteredSquare(Bitmap src, Rectangle bbox, int targetSize, float fillRatio) {
        var dst = new Bitmap(targetSize, targetSize, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(dst)) {
            g.Clear(Color.Transparent);
            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
            g.SmoothingMode = SmoothingMode.HighQuality;
            g.PixelOffsetMode = PixelOffsetMode.HighQuality;
            float maxDim = Math.Max(bbox.Width, bbox.Height);
            float scale = (targetSize * fillRatio) / maxDim;
            float dw = bbox.Width * scale;
            float dh = bbox.Height * scale;
            float dx = (targetSize - dw) * 0.5f;
            float dy = (targetSize - dh) * 0.5f;
            g.DrawImage(src, new RectangleF(dx, dy, dw, dh), bbox, GraphicsUnit.Pixel);
        }
        return dst;
    }

    private static void WriteIco(string path, int[] sizes, List<byte[]> pngFrames) {
        using (var fs = new FileStream(path, FileMode.Create, FileAccess.Write))
        using (var bw = new BinaryWriter(fs)) {
            bw.Write((ushort)0);
            bw.Write((ushort)1);
            bw.Write((ushort)sizes.Length);
            int offset = 6 + 16 * sizes.Length;
            for (int i = 0; i < sizes.Length; i++) {
                int sz = sizes[i];
                bw.Write((byte)(sz >= 256 ? 0 : sz));
                bw.Write((byte)(sz >= 256 ? 0 : sz));
                bw.Write((byte)0);
                bw.Write((byte)0);
                bw.Write((ushort)1);
                bw.Write((ushort)32);
                bw.Write((uint)pngFrames[i].Length);
                bw.Write((uint)offset);
                offset += pngFrames[i].Length;
            }
            for (int i = 0; i < sizes.Length; i++) {
                bw.Write(pngFrames[i]);
            }
        }
    }

    private static byte[] LoadArgb(Bitmap bmp) {
        var rect = new Rectangle(0, 0, bmp.Width, bmp.Height);
        var data = bmp.LockBits(rect, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        var bytes = new byte[bmp.Width * bmp.Height * 4];
        Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
        bmp.UnlockBits(data);
        return bytes;
    }

    private static Bitmap SaveArgb(byte[] bytes, int w, int h) {
        var bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb);
        var rect = new Rectangle(0, 0, w, h);
        var data = bmp.LockBits(rect, ImageLockMode.WriteOnly, PixelFormat.Format32bppArgb);
        Marshal.Copy(bytes, 0, data.Scan0, bytes.Length);
        bmp.UnlockBits(data);
        return bmp;
    }
}
'@

Add-Type -TypeDefinition $csharp -ReferencedAssemblies System.Drawing
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
[IconProcessor]::ProcessMainRustIcon(
    $MainIconSrc,
    (Join-Path $OutDir "RustyToys.png"),
    (Join-Path $OutDir "RustyToys.ico")
)
[IconProcessor]::SliceSheetIcons($SheetSrc, $OutDir)
Get-ChildItem $OutDir | Sort-Object Name | Select-Object Name, Length | Format-Table -AutoSize
