import type { ConversionReport, RunConversionRequest } from "../types";
import { DAEMON_HTTP, isTauri, tauriInvoke } from "./transport";

export async function runConversion(req: RunConversionRequest): Promise<ConversionReport> {
  if (isTauri()) {
    return tauriInvoke<ConversionReport>("run_conversion", {
      inputFiles: req.input_files,
      outputDir: req.output_dir,
      targetFormat: req.target_format,
      bitrateKbps: req.bitrate_kbps,
      lossyToLosslessPolicy: req.lossy_to_lossless_policy,
    });
  }
  const res = await fetch(`${DAEMON_HTTP}/api/converter/run`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json() as Promise<ConversionReport>;
}
