# Sculta Grid

Interactive evolutionary 3D blockout studio built with **Rune** (`anomalyco/rune`) and **Sculta** (`wrong-nebula/sculta`), styled with NEN's monochrome `paper` / `ink` design system, embedded `OpenMono` typography, and `nen-icons`.

Start with a single viewport, divide it into `1..=24` aspect-matched sub-windows, generate variations via instant parametric Sculta-Pipe synthesis or a local LLM (Ollama / `llama-server` / oMLX), click a preferred shape to evolve, pin 2+ shapes for crossover breeding, reject weak slots in place, edit Sculta-Pipe live in the Inspector, and drag any viewport to orbit.

## Run

```bash
cargo run --manifest-path apps/sculta-grid/Cargo.toml
```

Build a release binary and macOS `.app` bundle (`apps/sculta-grid/target/release/Sculta Grid.app`), or package an ad-hoc signed drag-to-Applications `.dmg`:

```bash
apps/sculta-grid/scripts/bundle-macos.sh
apps/sculta-grid/scripts/package-dmg.sh
```

Headless Rune snapshots:

```bash
BIN=apps/sculta-grid/target/debug/sculta-grid
"$BIN" --scene single --snap single.png
"$BIN" --scene grid10 --snap grid10.png
"$BIN" --scene ink --snap ink.png
"$BIN" --scene taste --snap taste.png
"$BIN" --scene inspector --snap inspector.png
"$BIN" --scene llm --snap llm.png
"$BIN" --scene compare --snap compare.png
"$BIN" --scene kitbash --snap kitbash.png
```

## Features

- **Dynamic grid subdivision (`1..=24`) & live resize reflow**: Step with `−` / `+` or presets `1, 2, 4, 6, 9, 10, 12, 16`. Every cell renders with an aspect-matched `Camera` and automatically re-renders when resizing or fullscreening the window.
- **Click to evolve, drag to orbit, zoom/pan, `sync`, `spin`, `diff` & `sheet`**:
  - Click any viewport to evolve; drag to orbit; **Shift-drag** to pan; **scroll wheel / trackpad pinch** to zoom.
  - Toggle **`sync`** to orbit/zoom/pan all cells together; toggle **`spin`** for live turntable showcase rotation; toggle **`diff`** for a world-space parent ghost overlay.
  - Click **`sheet` / `batch`** (`⌘⇧E`) to batch-export all (or pinned) cells as `.glb` + `.sculta` along with a monochrome `contact_sheet.png`.
- **Directional Mutation Bar (`steer`)**:
  - One-click refinement chips (`wider`, `sleeker`, `taller`, `chunkier`, `curved`, `brutalist`, `hollowed`, `metallic`, `matte`, `glow`) plus a freeform input that steers the current lineage (parametric & Local LLM) and nudges taste weights without resetting history.
- **Visual Lineage Strip & Shape Stash Thumbnails**:
  - Winning ancestors appear in a bottom **Lineage** strip with live 3D thumbnails—click any ancestor to branch from it or click the merge icon to cross it with the current grid.
  - **Shape Stash** entries display cached 3D thumbnails alongside `load`, `evolve`, `cross`, and remove controls.
- **Live Parametric Sliders & Editable Inspector**:
  - Drag horizontal sliders in **`PARAMETERS`** (parametric genome traits or extracted numeric constants on hand-edited/LLM scripts) to sculpt geometry live, alongside the multiline Sculta-Pipe editor (`⌘↵` re-run), `stash`, and `.sculta` / `.glb` / `.stl` / `.step` / `.svg` export.
- **Pin/Crossover & Reject-in-Place**:
  - Pin 2+ cells and click **`breed (N)`** (`⌘B`) to cross over their proportions, traits, or Sculta-Pipe scripts.
  - Click **`×`** on a cell to negatively train the taste model and immediately replace only that slot.
- **Named Taste Profiles & Persistent Shape Stash**:
  - Online Bradley-Terry (logistic SGD) preference learning over 14 geometric & material features, organized into switchable/creatable profiles (`~/Library/Application Support/sculta-grid/profiles/<name>.json`, auto-migrating legacy `taste.json`).
  - Click **`stash`** in the Inspector to bookmark shapes into `stash.json`, then **`load`**, **`evolve`**, or **`cross`** them across sessions.
- **Parametric Kitbasher, Streaming Local LLM & Multi-Model Arena**:
  - **Parametric**: 12 archetypes (`spaceship`, `mech`, `drone`, `vehicle`, `building`, `furniture`, `weapon`, `helmet`, `gadget`, `vessel`, `crystal`, plus a prompt-driven `kitbash` composer parsing proportion, geometry, and color keywords).
  - **Streaming Local LLM**: Inline **`llm`** sidebar tab with presets for Ollama (`127.0.0.1:11434`), `llama.cpp` (`127.0.0.1:8080/v1`, with `sculta_lang::SPEC_PIPE_GBNF` constrained decoding toggle), and oMLX / MLX (`127.0.0.1:8000/v1`). Tokens stream live into loading cells and the Inspector over NDJSON / SSE.
  - **Multi-Model Arena**: Enable **`arena`** with 2+ local models to round-robin cells across models and track a persistent **`LEADERBOARD`** (`arena.json`) of cross-model win rates and average latency from your taste picks.
- **Live Editable Inspector & Export**: Multiline Sculta-Pipe editor with live `re-run` (`⌘↵`), `revert`, `stash`, custom-script evolution (`mutate_raw_script`), and `.sculta` / `.glb` / `.stl` / `.step` / `.svg` export to `./exports/`.

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `1`–`9` | Pick cell `#01`–`#09` and evolve |
| `R` / `⌘R` | Reset all orbit cameras |
| `⌘K` | Focus prompt input |
| `⌘↵` | Re-run edited Inspector script (or generate) |
| `⌘E` | Generate fresh variations |
| `⌘B` | Breed 2+ pinned cells |
| `⌘Z` | Undo generation |
| `⌘T` | Toggle `paper` / `ink` theme |
| `Esc` | Clear pins or close sidebar |
| `⌘Q` | Quit |

## Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `SCULTA_LLM_ENDPOINT` | `http://127.0.0.1:11434` | Ollama base URL or OpenAI-compatible `/v1` URL |
| `SCULTA_LLM_MODEL` | First detected model (`qwen2.5:3b`) | Model name to query |
| `SCULTA_LLM_CONCURRENCY` | `2` | Max concurrent local LLM requests (`1..=4`) |
| `SCULTA_LLM_GBNF` | `0` | Set `1` to enable `SPEC_PIPE_GBNF` on OpenAI-compat backends |
| `SCULTA_BIN` | Auto-detected (`../../target/*/sculta` or `PATH`) | Path to `sculta` CLI binary for CLI runner mode |
| `SCULTA_GRID_TASTE` | `~/Library/Application Support/sculta-grid/taste.json` | Persisted taste model JSON path |
