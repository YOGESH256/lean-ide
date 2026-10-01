// Bundled Python basics pack: the same data-only format an external pack uses.
import { buildPack, type PackFiles } from "../../core/packformat";
import pack from "./pack.json";
import lessons from "./lessons.json";
import errors from "./errors.json";

export const files = { pack, lessons, errors } as unknown as PackFiles;
export const load = () => buildPack(files);
