import { describe, expect, it } from "vitest";
import { codecLabel, isLosslessCodec } from "./codecs";

describe("isLosslessCodec", () => {
  it("reconoce los codecs sin pérdida (espejo de AudioFormat::is_lossless)", () => {
    for (const codec of ["flac", "alac", "wav", "aiff", "wv"]) {
      expect(isLosslessCodec(codec)).toBe(true);
    }
  });

  it("rechaza los codecs con pérdida", () => {
    for (const codec of ["mp3", "opus", "aac", "vorbis"]) {
      expect(isLosslessCodec(codec)).toBe(false);
    }
  });

  it("tolera mayúsculas y espacios", () => {
    expect(isLosslessCodec(" FLAC ")).toBe(true);
    expect(isLosslessCodec("MP3")).toBe(false);
  });
});

describe("codecLabel", () => {
  it("devuelve el codec en mayúsculas y recortado", () => {
    expect(codecLabel("mp3")).toBe("MP3");
    expect(codecLabel(" flac ")).toBe("FLAC");
    expect(codecLabel("vorbis")).toBe("VORBIS");
  });
});
