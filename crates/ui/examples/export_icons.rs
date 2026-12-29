//! Writes `assets/icons/*.svg` for every icon of `src/icons.rs`, from the
//! Material Symbols font. Needs `--features export-icons`.

use gpui_material_symbols::{Style, Symbol};
use std::{fs, path::Path};
use turbocord_ui::icons::Glyph;

fn main() -> anyhow::Result<()> {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
    fs::remove_dir_all(&out)?;
    fs::create_dir_all(&out)?;
    let mut unknown = Vec::new();
    for glyph in Glyph::ALL {
        let (name, filled, file) = glyph.source();
        match Symbol::named(name) {
            Some(symbol) => {
                let svg = symbol.icon().style(Style::Rounded).filled(filled).to_svg()?;
                fs::write(out.join(format!("{file}.svg")), svg)?;
            }
            None => unknown.push(name),
        }
    }
    anyhow::ensure!(unknown.is_empty(), "unknown icons: {unknown:?}");
    Ok(())
}
