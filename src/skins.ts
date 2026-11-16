import { invoke } from "@tauri-apps/api/core";

export interface SkinEntry {
  /** Menu id suffix: `bundled:<file>` or `user:<file>`. */
  key: string;
  name: string;
  url: string;
}

interface BundledSkin {
  file: string;
  name: string;
  group: string;
}

/** Skins shipped in `public/skins`, plus any `.wsz` files in the user's Skins folder. */
export async function loadSkinList(): Promise<SkinEntry[]> {
  const list: SkinEntry[] = [];
  try {
    const res = await fetch("/skins/skins.json");
    const bundled = (await res.json()) as BundledSkin[];
    for (const s of bundled) {
      list.push({ key: `bundled:${s.file}`, name: s.name, url: `/skins/${encodeURIComponent(s.file)}` });
    }
  } catch (e) {
    console.warn("Could not read bundled skins", e);
  }
  try {
    const user = await invoke<{ name: string; file: string }[]>("user_skins");
    for (const s of user) {
      const bytes = await invoke<ArrayBuffer>("read_user_skin", { file: s.file });
      const url = URL.createObjectURL(new Blob([bytes], { type: "application/zip" }));
      list.push({ key: `user:${s.file}`, name: s.name, url });
    }
  } catch (e) {
    console.warn("Could not read user skins", e);
  }
  return list;
}
