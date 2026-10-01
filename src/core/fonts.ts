// Bundled typefaces: Bricolage Grotesque (display), Inter (UI) and JetBrains Mono (code). Only the Latin
// subsets ship; other scripts fall back to the system font. Registered from JS so startup can
// wait for them briefly and show the window without a font swap.

import interLatin from "@fontsource-variable/inter/files/inter-latin-opsz-normal.woff2?url";
import interLatinExt from "@fontsource-variable/inter/files/inter-latin-ext-opsz-normal.woff2?url";
import monoLatin from "@fontsource-variable/jetbrains-mono/files/jetbrains-mono-latin-wght-normal.woff2?url";
import monoLatinExt from "@fontsource-variable/jetbrains-mono/files/jetbrains-mono-latin-ext-wght-normal.woff2?url";
import monoLatinItalic from "@fontsource-variable/jetbrains-mono/files/jetbrains-mono-latin-wght-italic.woff2?url";
import displayLatin from "@fontsource-variable/bricolage-grotesque/files/bricolage-grotesque-latin-opsz-normal.woff2?url";

const LATIN =
  "U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD";
const LATIN_EXT =
  "U+0100-02BA,U+02BD-02C5,U+02C7-02CC,U+02CE-02D7,U+02DD-02FF,U+0304,U+0308,U+0329,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C0,U+2113,U+2C60-2C7F,U+A720-A7FF";

interface Face {
  family: string;
  url: string;
  range: string;
  style?: "normal" | "italic";
}

const FACES: Face[] = [
  { family: "Bricolage Grotesque Variable", url: displayLatin, range: LATIN },
  { family: "Inter Variable", url: interLatin, range: LATIN },
  { family: "Inter Variable", url: interLatinExt, range: LATIN_EXT },
  { family: "JetBrains Mono Variable", url: monoLatin, range: LATIN },
  { family: "JetBrains Mono Variable", url: monoLatinExt, range: LATIN_EXT },
  { family: "JetBrains Mono Variable", url: monoLatinItalic, range: LATIN, style: "italic" },
];

/** Registers the faces and resolves when the Latin ones load, or after `timeoutMs`, whichever is first. */
export async function loadFonts(timeoutMs = 350): Promise<void> {
  if (typeof FontFace === "undefined") return;
  const loads: Promise<unknown>[] = [];
  for (const f of FACES) {
    const face = new FontFace(f.family, `url(${f.url}) format("woff2")`, {
      weight: "100 900",
      style: f.style ?? "normal",
      unicodeRange: f.range,
      display: "swap",
    });
    document.fonts.add(face);
    if (f.range === LATIN && f.style !== "italic") loads.push(face.load());
  }
  await Promise.race([Promise.allSettled(loads), new Promise((r) => setTimeout(r, timeoutMs))]);
}
