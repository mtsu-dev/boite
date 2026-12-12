import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { DownloadSpec } from './speech-models.ts';
import { safeEntryPath } from './providers/install-unpack.ts';

const NEEDLE = 'https://huggingface.co/Cactus-Compute/needle3/resolve/c7c415a3d1b3d929014bc6e866d51ebb971f7089/';
const NEMOTRON = 'https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-560ms-int8-2026-06-11/resolve/ab43d895f5985b1bbab8b6eac8607fcdc05343f3/';
const PARAKEET = 'https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/ed5d745623472f97cfc2e6c2916ee248798fc5a8/';
const COHERE = 'https://huggingface.co/csukuangfj2/sherpa-onnx-cohere-transcribe-14-lang-int8-2026-04-01/resolve/156a470cf08eefe706a0004f3c52d9ee567ca7a0/';

export interface SpeechArtifact extends DownloadSpec { file: string }
const artifact = (file: string, url: string, bytes: number, sha256: string): SpeechArtifact => ({ file, url, bytes, sha256 });

/** Immutable upstream revisions, with every model component verified before activation. */
export const NEMOTRON_FILES: readonly SpeechArtifact[] = [
  artifact('encoder.int8.onnx', `${NEMOTRON}encoder.int8.onnx`, 657601403, '012e9321373af99021415e0b0eb3ec827b4be3153be6f30d9b448fe65e896e68'),
  artifact('decoder.int8.onnx', `${NEMOTRON}decoder.int8.onnx`, 14978075, '19f9c98fc6d0a2c33a65a43b36fdb2e914c26c0aa9764be3aebc502a1e982fb0'),
  artifact('joiner.int8.onnx', `${NEMOTRON}joiner.int8.onnx`, 9504438, '4101c7c679a0bc30483794b27a059e34e79232aa2068d78d51231a22c8b0d7ce'),
  artifact('tokens.txt', `${NEMOTRON}tokens.txt`, 131440, '729cc103155bafa785f9cd45746cd41cabe97eab7182fc04d594129587958f8a'),
];

/** NVIDIA Parakeet TDT 0.6B v3, CC-BY-4.0: 25 European languages, detected. */
export const PARAKEET_FILES: readonly SpeechArtifact[] = [
  artifact('encoder.int8.onnx', `${PARAKEET}encoder.int8.onnx`, 652282294, '1afbe69c1ffdabee94755f42e4daf1d93549131a3da11356bda84fcef0f2c479'),
  artifact('decoder.int8.onnx', `${PARAKEET}decoder.int8.onnx`, 11845274, '0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5'),
  artifact('joiner.int8.onnx', `${PARAKEET}joiner.int8.onnx`, 6355277, 'cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98'),
  artifact('tokens.txt', `${PARAKEET}tokens.txt`, 93939, 'd58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d'),
];

/** Cohere Transcribe 03-2026, Apache 2.0: 14 languages, named in advance. The encoder's weights sit in its `.data` file. */
export const COHERE_FILES: readonly SpeechArtifact[] = [
  artifact('encoder.int8.onnx.data', `${COHERE}encoder.int8.onnx.data`, 2731503072, 'bcf1b7148c8518ae52df1ad2d2fc2b4e89261ea23e6c874eef1d9f55bcbaa4a3'),
  artifact('encoder.int8.onnx', `${COHERE}encoder.int8.onnx`, 3090822, 'cf704f8cfa90e3f0a76f9ffc05998bdf00ba9ae983192c14a85a3a5eb008b367'),
  artifact('decoder.int8.onnx', `${COHERE}decoder.int8.onnx`, 153250705, '8372ca6c8ff4db8b916ca3592f5c757a715e691b9edec751ba19b29fc854baf9'),
  artifact('tokens.txt', `${COHERE}tokens.txt`, 207437, '013ede043ae2480e3a9205cc34550d9686100cc682bacc90f702facdfbb93035'),
];

/** A sherpa-onnx model: its directory under speech/ and its components, the catalogue's primary file first. */
export interface SherpaModel { dir: string; files: readonly SpeechArtifact[] }
const SHERPA_MODELS: Record<string, SherpaModel> = {
  'nemotron-streaming': { dir: 'nemotron', files: NEMOTRON_FILES },
  'parakeet-v3': { dir: 'parakeet', files: PARAKEET_FILES },
  'cohere-transcribe': { dir: 'cohere', files: COHERE_FILES },
};
export function sherpaModel(id: string): SherpaModel | undefined {
  return Object.hasOwn(SHERPA_MODELS, id) ? SHERPA_MODELS[id] : undefined;
}

const WHISTLE_BINARIES: Record<string, SpeechArtifact> = {
  'linux-x64': artifact('needle', `${NEEDLE}linux-x86_64/needle`, 1517200, 'b197ceaef3b300a0b14c3a4fde92305527e43f9256c53d2a53d2a2fe8fe69678'),
  'linux-arm64': artifact('needle', `${NEEDLE}linux-arm64/needle`, 1409312, 'bcf48b66a3e1834e8cb92c9f9998d85d4618d3e949c8a9d293116749a1f0d205'),
  'win32-x64': artifact('needle.exe', `${NEEDLE}windows-x86_64/needle.exe`, 1540096, 'c70ca998f6c542c862c06c22352046e303ef5c769384069ee25cef9f4667e4cf'),
  'win32-arm64': artifact('needle.exe', `${NEEDLE}windows-arm64/needle.exe`, 1331712, '078a7659770c5117458abf23b320e7de603aeac8d0d9cbbb31eb65eedbc0795d'),
  'darwin-arm64': artifact('needle', `${NEEDLE}macos-arm64/needle`, 1073160, 'f52c9ce7c05ef44e8d8441584aec9e6ac6054f811866eacd70f33da2462577dc'),
};

const SHERPA_PACKAGES: Record<string, [string, number, string]> = {
  'linux-x64': ['linux-x64', 11089653, '13291bcd825da5858ca27a35443e9a2c229a40616c0910086de2db12c5c9312c'],
  'linux-arm64': ['linux-arm64', 13910679, 'e1671ad6e94e51947229a5736d06022780f3fba967da8d917173cd9765902ee8'],
  'win32-x64': ['win-x64', 8894875, 'fe522f02a5c113c2567a43982107ef41ae517f9a431931e90731e7e4d4341073'],
  'darwin-x64': ['darwin-x64', 11191481, '3e583d3423160cb8a0f9316008e293ad9a6b66c63e1966ad399a88300390fbaa'],
  'darwin-arm64': ['darwin-arm64', 10047754, 'e1abc1d9676478996574de922e55714d80b4500b860bc4e7349aa01cd0ea4929'],
};

export function whistleRuntime(platform = process.platform, arch = process.arch): SpeechArtifact | undefined {
  return WHISTLE_BINARIES[`${platform}-${arch}`];
}

export function sherpaRuntime(platform = process.platform, arch = process.arch): SpeechArtifact[] | null {
  const pkg = SHERPA_PACKAGES[`${platform}-${arch}`];
  if (!pkg) return null;
  const [suffix, bytes, sha256] = pkg;
  return [
    artifact('bindings.tgz', 'https://registry.npmjs.org/sherpa-onnx-node/-/sherpa-onnx-node-1.13.8.tgz', 11954, 'db2a7b8b18d950b6e9ca5c1c919afec33fd3dd2bfef1aade0bea5a9fe7a1f0f1'),
    artifact('native.tgz', `https://registry.npmjs.org/sherpa-onnx-${suffix}/-/sherpa-onnx-${suffix}-1.13.8.tgz`, bytes, sha256),
  ];
}

/** Small, pinned npm packages only. No install scripts, links, or arbitrary archive paths execute. */
export async function unpackSpeechRuntime(archive: string, target: string, signal: AbortSignal): Promise<void> {
  const { gunzipSync } = await import('fflate');
  // The largest uncompressed platform package is 35 MB. Cap allocation before inflating.
  const compressed = new Uint8Array(await Bun.file(archive).arrayBuffer());
  const size = new DataView(compressed.buffer, compressed.byteOffset, compressed.byteLength).getUint32(compressed.length - 4, true);
  if (size > 40 * 1024 * 1024) throw new Error('speech runtime: archive exceeds 40 MiB');
  const tar = gunzipSync(compressed, { out: new Uint8Array(size) });
  const text = (from: number, to: number) => new TextDecoder().decode(tar.subarray(from, to)).split('\0')[0]!;
  mkdirSync(target, { recursive: true });
  for (let offset = 0; offset + 512 <= tar.length;) {
    signal.throwIfAborted();
    const name = text(offset, offset + 100);
    if (!name) break;
    const bytes = Number.parseInt(text(offset + 124, offset + 136).trim(), 8);
    const type = tar[offset + 156];
    if (!Number.isSafeInteger(bytes) || bytes < 0 || offset + 512 + bytes > tar.length) throw new Error('speech runtime: invalid tar size');
    if (safeEntryPath(name) !== name || !name.startsWith('package/') || text(offset + 345, offset + 500)) throw new Error(`speech runtime: unexpected path ${name}`);
    if (type !== 0 && type !== 48) throw new Error(`speech runtime: expected a regular file: ${name}`);
    const file = name.slice(8);
    if (file.includes('/')) throw new Error(`speech runtime: unexpected nested file ${name}`);
    writeFileSync(join(target, file), tar.subarray(offset + 512, offset + 512 + bytes), { mode: 0o600 });
    offset += 512 + Math.ceil(bytes / 512) * 512;
    await new Promise<void>(done => setImmediate(done));
  }
}
