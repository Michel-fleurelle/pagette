# Réutilise la toolchain locale du spike si cargo n'est pas dans le PATH,
# et son target/ pour ne pas recompiler les dépendances Typst.
PAGETTE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SPIKE_DIR="$PAGETTE_DIR/../pagette-spike"
if ! command -v cargo >/dev/null 2>&1 && [ -x "$SPIKE_DIR/toolchain/cargo/bin/cargo" ]; then
  export RUSTUP_HOME="$SPIKE_DIR/toolchain/rustup"
  export CARGO_HOME="$SPIKE_DIR/toolchain/cargo"
  export PATH="$SPIKE_DIR/toolchain/cargo/bin:$PATH"
fi
if [ -d "$SPIKE_DIR/target" ] && [ -z "${CARGO_TARGET_DIR:-}" ]; then
  export CARGO_TARGET_DIR="$SPIKE_DIR/target"
fi
cd "$PAGETTE_DIR"
# Assets PNG régénérés localement (non versionnés, voir generate-assets.py)
python3 "$PAGETTE_DIR/scripts/generate-assets.py" >/dev/null
