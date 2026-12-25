// Builds sound-guard and puts it where Tauri looks for programs to ship beside the app.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync } from 'node:fs';

const target = execFileSync('rustc', ['--print', 'host-tuple'], { encoding: 'utf8' }).trim();
execFileSync('cargo', ['build', '--release', '-p', 'sound-routing', '--bin', 'sound-guard'], {
  stdio: 'inherit',
});
mkdirSync('src-tauri/binaries', { recursive: true });
const built = process.env.CARGO_TARGET_DIR ?? 'target';
copyFileSync(`${built}/release/sound-guard.exe`, `src-tauri/binaries/sound-guard-${target}.exe`);
