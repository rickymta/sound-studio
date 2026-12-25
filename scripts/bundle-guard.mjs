// Builds karaoke-guard and puts it where Tauri looks for programs to ship beside the app.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync } from 'node:fs';

const target = execFileSync('rustc', ['--print', 'host-tuple'], { encoding: 'utf8' }).trim();
execFileSync('cargo', ['build', '--release', '-p', 'karaoke-routing', '--bin', 'karaoke-guard'], {
  stdio: 'inherit',
});
mkdirSync('src-tauri/binaries', { recursive: true });
copyFileSync('target/release/karaoke-guard.exe', `src-tauri/binaries/karaoke-guard-${target}.exe`);
