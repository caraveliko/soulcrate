import type { FacetCount } from "../types";

export interface GenreFamilyDef {
  id: string;
  label: string;
  hue: number;
  patterns: RegExp[];
}

export const GENRE_FAMILIES: GenreFamilyDef[] = [
  {
    id: "wave_dark",
    label: "Wave & Oscuro",
    hue: 32,
    patterns: [
      /post[- ]?punk/i,
      /dark\s?wave/i,
      /gothic/i,
      /goth\b/i,
      /cold\s?wave/i,
      /death\s?rock/i,
      /neo\s?folk/i,
      /new\s?wave/i,
      /shoegaze/i,
      /ethereal/i,
      /dream\s?pop/i,
      /no\s?wave/i,
      /batcave/i,
      /minimal\s?wave/i,
    ],
  },
  {
    id: "electronic",
    label: "Electrónica & Industrial",
    hue: 206,
    patterns: [
      /electronic/i,
      /minimal\s?electro/i,
      /\bebm\b/i,
      /synth/i,
      /industrial/i,
      /electro/i,
      /ambient/i,
      /techno/i,
      /house/i,
      /idm/i,
      /noise/i,
      /experimental/i,
      /trance/i,
      /breakbeat/i,
      /drum\s?n?\s?bass/i,
      /kraft/i,
      /wave\b/i,
      /dark\s?ambient/i,
      /power\s?electronics/i,
      /krautrock/i,
      /drone/i,
    ],
  },
  {
    id: "metal",
    label: "Metal",
    hue: 12,
    patterns: [
      /black\s?metal/i,
      /death\s?metal/i,
      /thrash/i,
      /doom/i,
      /heavy\s?metal/i,
      /speed\s?metal/i,
      /sludge/i,
      /grind/i,
      /metal/i,
      /stiner/i,
      /stoner/i,
    ],
  },
  {
    id: "punk",
    label: "Punk & Hardcore",
    hue: 46,
    patterns: [
      /punk/i,
      /hardcore/i,
      /crust/i,
      /anarcho/i,
      /\boi!?$/i,
      /garage/i,
      /skate/i,
      /emo\b/i,
      /screamo/i,
      /psychobilly/i,
    ],
  },
  {
    id: "rock_roots",
    label: "Rock & Roots",
    hue: 28,
    patterns: [
      /rockabilly/i,
      /blues/i,
      /folk/i,
      /country/i,
      /surf/i,
      /rock\b/i,
      /indie/i,
      /alt(ernative)?/i,
      /psych/i,
      /grunge/i,
      /progressive/i,
      /classic/i,
      /jazz/i,
      /soul/i,
      /funk/i,
      /reggae/i,
      /ska\b/i,
      /dub\b/i,
      /pop\b/i,
      /soundtrack/i,
    ],
  },
];

export interface GroupedGenreFamily {
  id: string;
  label: string;
  hue: number;
  genres: FacetCount[];
  totalAlbums: number;
}

export function classifyGenre(name: string): GenreFamilyDef {
  for (const fam of GENRE_FAMILIES) {
    if (fam.patterns.some((rx) => rx.test(name))) {
      return fam;
    }
  }
  return { id: "other", label: "Otros", hue: 36, patterns: [] };
}

export function groupGenresByFamily(
  genres: FacetCount[],
  sortMode: "count" | "alpha" = "count",
): GroupedGenreFamily[] {
  const buckets = new Map<string, GroupedGenreFamily>();

  for (const g of genres) {
    const fam = classifyGenre(g.name);
    let bucket = buckets.get(fam.id);
    if (!bucket) {
      bucket = {
        id: fam.id,
        label: fam.label,
        hue: fam.hue,
        genres: [],
        totalAlbums: 0,
      };
      buckets.set(fam.id, bucket);
    }
    bucket.genres.push(g);
    bucket.totalAlbums += g.count;
  }

  const order = [...GENRE_FAMILIES.map((f) => f.id), "other"];
  const list = Array.from(buckets.values());
  list.sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));

  for (const fam of list) {
    fam.genres.sort((a, b) =>
      sortMode === "alpha"
        ? a.name.localeCompare(b.name, "es", { sensitivity: "base" })
        : b.count - a.count || a.name.localeCompare(b.name, "es", { sensitivity: "base" }),
    );
  }

  return list;
}
