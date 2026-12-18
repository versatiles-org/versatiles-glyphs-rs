# Prints the version of the versatiles_glyphs package, e.g. "0.11.0".
# Named explicitly, because the workspace also holds versatiles_glyphs_wasm.
cargo pkgid -p versatiles_glyphs | sed 's/.*[#@]//'
