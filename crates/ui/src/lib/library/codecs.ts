/**
 * Helpers puros para la columna «Códec» de la tabla de pistas.
 *
 * El backend guarda el codec real POR fichero en `tracks.codec`
 * (minúsculas: "flac", "mp3", "vorbis"…; ver `AudioFormat::codec_str` en
 * crates/core/src/models/library.rs), mientras que `TrackListItem.format`
 * es el formato dominante del ÁLBUM (denormalizado a propósito, ver
 * `row_to_track_list_item` en crates/db/src/repository/helpers.rs).
 * La columna de pistas debe mostrar el codec de la pista, no el del álbum.
 */

/** Codecs sin pérdida; espejo de `AudioFormat::is_lossless` (crates/core/src/models/library.rs). */
const LOSSLESS_CODECS: ReadonlySet<string> = new Set(["flac", "alac", "wav", "aiff", "wv"]);

/** Devuelve `true` si el codec de la pista (minúsculas) es sin pérdida. */
export function isLosslessCodec(codec: string): boolean {
  return LOSSLESS_CODECS.has(codec.trim().toLowerCase());
}

/** Etiqueta de visualización del badge de codec: mayúsculas, sin más cambios. */
export function codecLabel(codec: string): string {
  return codec.trim().toUpperCase();
}
