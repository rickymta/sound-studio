// Fetches the original VB-CABLE package and unpacks it, unchanged, where Tauri looks for files to
// ship. VB-Audio allows this: https://vb-audio.com/Services/licensing.htm
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

const URL = 'https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip';
const SHA256 = 'bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90';
// VB-Audio publishes no checksum: this is of our own download of 2026-12-29. The setup in it is signed
// by VB-Audio's author and the driver by Microsoft; `checkSignatures` looks at that again.
const ZIP = 'src-tauri/vb-cable.zip';
const FOLDER = 'src-tauri/vb-cable';
// The app refuses to run a package that differs from this list.
const LIST = 'crates/sound-routing/vb-cable.sha256';

const sum = (bytes) => createHash('sha256').update(bytes).digest('hex');

export function isPinned(bytes) {
  return sum(bytes) === SHA256;
}

async function bundle() {
  if (!existsSync(ZIP) || !isPinned(readFileSync(ZIP))) {
    console.log(`Downloading ${URL} (their server is slow: up to a few minutes)`);
    const response = await fetch(URL);
    if (!response.ok) throw new Error(`${URL}: HTTP ${response.status}`);
    const bytes = Buffer.from(await response.arrayBuffer());
    if (!isPinned(bytes)) throw new Error(`${URL} is not the package that was checked`);
    writeFileSync(ZIP, bytes);
  }
  rmSync(FOLDER, { recursive: true, force: true });
  mkdirSync(FOLDER);
  // The tar of Windows reads zip files; the one of Git Bash does not.
  execFileSync(`${process.env.SystemRoot}\\System32\\tar.exe`, ['-xf', ZIP, '-C', FOLDER]);
  const unpacked = readdirSync(FOLDER).map((f) => `${sum(readFileSync(`${FOLDER}/${f}`))}  ${f}`);
  const listed = readFileSync(LIST, 'utf8').trim().split(/\r?\n/);
  if (unpacked.sort().join() !== listed.sort().join())
    throw new Error(`${LIST} is of another package`);
  checkSignatures();
}

function checkSignatures() {
  const command = `foreach ($f in 'VBCABLE_Setup_x64.exe', 'vbaudio_cable64_win10.cat') {
    $s = Get-AuthenticodeSignature "${FOLDER}/$f"
    if ($s.Status -ne 'Valid') { throw "$($f): $($s.Status)" }
    "$($f): $($s.SignerCertificate.Subject)"
  }`;
  // Another PowerShell's modules would hide those of this one.
  const { PSModulePath: _, ...env } = process.env;
  const args = ['-NoProfile', '-Command', `$ErrorActionPreference = 'Stop'; ${command}`];
  execFileSync('powershell.exe', args, { stdio: 'inherit', env });
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) await bundle();
