// Icons from Lucide (ISC), imported one by one so the bundle carries only what is used.
// icon(name) keeps the app's short names; fileIcon(name) picks a tinted glyph per file type.

import {
  ArrowLeft, ArrowRight, BookOpen, Braces, Check, ChevronRight, Circle, CircleCheck, CircleDot, Clock, CodeXml,
  Command, CornerDownLeft, Database, Ellipsis, File, FileArchive, FileBraces, FileCode, FileCog, FileImage, FileLock,
  FilePlus, FileSpreadsheet, FileTerminal, FileText, Folder, FolderOpen, FolderPlus, GitBranch, GitCommitHorizontal,
  GraduationCap, Hash, Keyboard, Layers, Lightbulb, LoaderCircle, Lock, Minus, Package, PanelBottom, PanelLeft, Pencil,
  Play, Plus, RefreshCw, Search, Sparkles, Square, SquareTerminal, Trash, TriangleAlert, Undo2, X, Zap, Info,
  CircleX, PartyPopper, Route, PackagePlus, ArrowUp, ArrowDown, Copy, FolderGit2,
  Pause, ArrowRightToLine, ArrowDownToLine, ArrowUpFromLine, RotateCw, Bug,
} from "lucide";

type IconNode = [string, Record<string, string | number | undefined>][];

const ICONS: Record<string, IconNode> = {
  play: Play, stop: Square, search: Search, file: File, fileText: FileText, fileCode: FileCode, filePlus: FilePlus,
  folder: Folder, folderOpen: FolderOpen, folderPlus: FolderPlus, folderGit: FolderGit2,
  book: BookOpen, learn: GraduationCap, route: Route, package: Package, packagePlus: PackagePlus,
  check: Check, circleCheck: CircleCheck, circleX: CircleX, command: Command, chevron: ChevronRight,
  circle: Circle, dot: CircleDot, alert: TriangleAlert, info: Info, bolt: Zap, x: X, lock: Lock, refresh: RefreshCw,
  trash: Trash, pencil: Pencil, layers: Layers, sparkle: Sparkles, branch: GitBranch, commit: GitCommitHorizontal,
  plus: Plus, minus: Minus, undo: Undo2, terminal: SquareTerminal, panelLeft: PanelLeft, panelBottom: PanelBottom,
  enter: CornerDownLeft, bulb: Lightbulb, loader: LoaderCircle, keyboard: Keyboard, clock: Clock, more: Ellipsis,
  arrowLeft: ArrowLeft, arrowRight: ArrowRight, arrowUp: ArrowUp, arrowDown: ArrowDown, party: PartyPopper, copy: Copy,
  code: CodeXml, braces: Braces, hash: Hash,
  pause: Pause, stepOver: ArrowRightToLine, stepIn: ArrowDownToLine, stepOut: ArrowUpFromLine, restart: RotateCw, bug: Bug,
};

const SVG_NS = "http://www.w3.org/2000/svg";

function build(node: IconNode, size: number, stroke: number): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", String(stroke));
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  for (const [tag, attrs] of node) {
    const el = document.createElementNS(SVG_NS, tag);
    for (const [k, v] of Object.entries(attrs)) if (v !== undefined) el.setAttribute(k, String(v));
    svg.append(el);
  }
  return svg;
}

/** Keeps the rendered stroke near 1.4px whatever the size. */
function strokeFor(size: number): number {
  return Math.min(2.4, Math.max(1.6, (1.4 * 24) / size));
}

export function icon(name: string, size = 16): SVGSVGElement {
  const svg = build(ICONS[name] ?? ICONS.dot, size, strokeFor(size));
  svg.classList.add("icon", `icon-${name}`);
  return svg;
}

/** Icon for a palette group name. */
export function groupIcon(group: string): string {
  const g = group.toLowerCase();
  if (g === "files" || g === "open" || g === "open files" || g === "recent") return "file";
  if (g === "lessons") return "learn";
  if (g === "packs") return "package";
  if (g === "changes") return "branch";
  if (g === "editor") return "code";
  if (g === "lean ide") return "command";
  return "bolt";
}

// ---- file types ------------------------------------------------------------

interface FileKind {
  node: IconNode;
  tone: string;
}

const byExt: Record<string, FileKind> = {};
function kind(exts: string[], node: IconNode, tone: string): void {
  for (const e of exts) byExt[e] = { node, tone };
}
kind(["py", "pyw", "pyi", "ipynb"], FileCode, "py");
kind(["js", "mjs", "cjs", "jsx"], FileCode, "js");
kind(["ts", "tsx", "mts", "cts"], FileCode, "ts");
kind(["json", "jsonc", "json5"], FileBraces, "json");
kind(["md", "mdx", "txt", "rst", "log"], FileText, "md");
kind(["html", "htm", "xml", "svelte", "vue"], FileCode, "web");
kind(["css", "scss", "sass", "less"], FileCode, "css");
kind(["sh", "bash", "zsh", "fish", "ps1", "bat"], FileTerminal, "shell");
kind(["toml", "yaml", "yml", "ini", "cfg", "conf", "env", "properties", "editorconfig"], FileCog, "config");
kind(["png", "jpg", "jpeg", "gif", "svg", "webp", "ico", "bmp"], FileImage, "image");
kind(["csv", "tsv", "xls", "xlsx", "parquet"], FileSpreadsheet, "data");
kind(["sql", "db", "sqlite", "sqlite3"], Database, "data");
kind(["zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "whl"], FileArchive, "muted");
kind(["rs"], FileCode, "rust");
kind(["go"], FileCode, "go");
kind(["c", "h", "cpp", "hpp", "cc", "java", "kt", "swift", "rb", "php", "lua", "r", "jl"], FileCode, "ts");

const byName: Record<string, FileKind> = {
  ".gitignore": { node: GitBranch, tone: "git" },
  ".gitattributes": { node: GitBranch, tone: "git" },
  ".gitmodules": { node: GitBranch, tone: "git" },
  "package-lock.json": { node: FileLock, tone: "muted" },
  "pnpm-lock.yaml": { node: FileLock, tone: "muted" },
  "yarn.lock": { node: FileLock, tone: "muted" },
  "cargo.lock": { node: FileLock, tone: "muted" },
  "poetry.lock": { node: FileLock, tone: "muted" },
  "requirements.txt": { node: FileCog, tone: "py" },
  "pyproject.toml": { node: FileCog, tone: "py" },
  "package.json": { node: FileBraces, tone: "js" },
  "dockerfile": { node: FileCog, tone: "ts" },
  "makefile": { node: FileTerminal, tone: "shell" },
  "readme.md": { node: BookOpen, tone: "md" },
  "license": { node: FileText, tone: "muted" },
};

export function fileTone(name: string): string {
  const lower = name.toLowerCase();
  if (byName[lower]) return byName[lower].tone;
  const ext = lower.includes(".") ? lower.slice(lower.lastIndexOf(".") + 1) : "";
  return byExt[ext]?.tone ?? "plain";
}

export function fileIcon(name: string, size = 16): SVGSVGElement {
  const lower = name.toLowerCase();
  const ext = lower.includes(".") ? lower.slice(lower.lastIndexOf(".") + 1) : "";
  const k = byName[lower] ?? byExt[ext];
  const svg = build(k?.node ?? File, size, strokeFor(size));
  svg.classList.add("icon", "ficon");
  svg.style.color = k ? `var(--ft-${k.tone})` : "var(--ink-3)";
  return svg;
}

export function folderIcon(open: boolean, size = 16): SVGSVGElement {
  const svg = build(open ? FolderOpen : Folder, size, strokeFor(size));
  svg.classList.add("icon", "ficon", "folder");
  return svg;
}

/** The brand mark: a leaning L with a caret. Used on the welcome screen. */
export function logo(size = 44): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 64 64");
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.classList.add("logo");
  svg.innerHTML = `
    <defs>
      <linearGradient id="lg-bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#34318a"/><stop offset="0.55" stop-color="#1b1a45"/><stop offset="1" stop-color="#0f0f22"/></linearGradient>
      <radialGradient id="lg-glow" cx="0.28" cy="0.12" r="0.9"><stop offset="0" stop-color="#8f8cff" stop-opacity="0.55"/><stop offset="1" stop-color="#8f8cff" stop-opacity="0"/></radialGradient>
      <linearGradient id="lg-ink" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#d9d7ff"/></linearGradient>
    </defs>
    <rect x="2" y="2" width="60" height="60" rx="15" fill="url(#lg-bg)"/>
    <rect x="2" y="2" width="60" height="60" rx="15" fill="url(#lg-glow)"/>
    <rect x="2.5" y="2.5" width="59" height="59" rx="14.5" fill="none" stroke="#ffffff" stroke-opacity="0.12"/>
    <path d="M27.8 18 L21.5 46 H37.5" fill="none" stroke="url(#lg-ink)" stroke-width="6.4" stroke-linecap="round" stroke-linejoin="round"/>
    <rect x="54.2" y="33" width="5" height="13" rx="2.5" transform="skewX(-12.7)" fill="#9d9aff"/>`;
  return svg;
}
