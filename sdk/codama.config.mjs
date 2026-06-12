// Codama generation pipeline for the CLEAVE SDK (TS kit + Rust clients).
// Run via: bun run sdk:gen

import { readFileSync, rmSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { createFromRoot, updateProgramsVisitor } from 'codama';
import { rootNodeFromAnchor } from '@codama/nodes-from-anchor';
import { renderVisitor as renderJavaScriptVisitor } from '@codama/renderers-js';
import { renderVisitor as renderRustVisitor } from '@codama/renderers-rust';

const __filename = fileURLToPath(import.meta.url);
const __dirname = dirname(__filename);
const root = resolve(__dirname, '..');

// Program ID read from Anchor.toml so it stays in sync on every redeploy.
// The IDL's `address` field is always empty from the test build, so we derive
// it here from the canonical source instead of hardcoding it.
const anchorToml = readFileSync(resolve(root, 'Anchor.toml'), 'utf8');
const programIdMatch = anchorToml.match(/cleave\s*=\s*"([^"]+)"/);
if (!programIdMatch) throw new Error('Could not find cleave program ID in Anchor.toml');
const PROGRAM_ID = programIdMatch[1];

const idlPath = resolve(root, 'target/idl/cleave.json');

// The renderers take the *package*/*crate* folder as their first arg and
// emit into `src/generated` within it.
const tsPackageFolder = resolve(root, 'sdk/ts');
const rustCrateFolder = resolve(root, 'sdk/rust');

const tsGenerated = resolve(tsPackageFolder, 'src/generated');
const rustGenerated = resolve(rustCrateFolder, 'src/generated');

// Clear previous generations so renames / removals don't leave stale files.
for (const dir of [tsGenerated, rustGenerated]) {
  rmSync(dir, { recursive: true, force: true });
}

// Strip the module prefixes Anchor 0.32 idl-build emits so the SDK gets clean
// identifiers; discriminators are explicit bytes in the IDL, so renaming is safe.
const idlRaw = readFileSync(idlPath, 'utf8').replace(/cleave::[a-z_]+::[a-z_]+::/g, '');
const idl = JSON.parse(idlRaw);

const codama = createFromRoot(rootNodeFromAnchor(idl));

// Force the program's publicKey since the IDL ships empty.
codama.update(
  updateProgramsVisitor({
    cleave: { publicKey: PROGRAM_ID },
  }),
);

// TypeScript (Solana Kit) renderer. `syncPackageJson: false` keeps the
// hand-written peerDep on @solana/kit untouched.
codama.accept(
  renderJavaScriptVisitor(tsPackageFolder, {
    formatCode: false,
    syncPackageJson: false,
  }),
);

// Rust renderer. `syncCargoToml: false` preserves the hand-written Cargo.toml.
codama.accept(
  renderRustVisitor(rustCrateFolder, {
    formatCode: false,
    syncCargoToml: false,
  }),
);

console.log('codama: rendered TS  ->', tsGenerated);
console.log('codama: rendered Rust ->', rustGenerated);
