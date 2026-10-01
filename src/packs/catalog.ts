// Packs bundled with the app. Externally installed packs are discovered at runtime (see Packs.init).
import type { CatalogEntry } from "../core/packs";
import pack from "./python-basics/pack.json";

export const catalog: CatalogEntry[] = [
  {
    manifest: { id: pack.id, name: pack.name, version: pack.version, description: pack.description, sizeBytes: pack.sizeBytes },
    builtin: true,
    load: () => import("./python-basics/index").then((m) => m.load()),
  },
];



