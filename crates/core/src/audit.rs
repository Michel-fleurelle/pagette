//! Auditeur : géométrie mesurée (backend) + modèle → diagnostics
//! actionnables (spec §8, catalogue complet M2).
//! Le noyau ne connaît pas Typst ; il reçoit un `Layout` mesuré.
//! Chaque diagnostic dit si sa mesure vient du rendu ou du modèle.
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::model::{
    caption_fields, cell_presentation, fmt_mm_fr, parse_width_mm, round1, table_cell_positions,
    Block, BlockKind, Document,
};

#[derive(Clone, Copy, Debug, Serialize)]
pub struct BBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl BBox {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
    pub fn rounded(&self) -> BBox {
        BBox {
            x: round1(self.x),
            y: round1(self.y),
            width: round1(self.width),
            height: round1(self.height),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Fragment {
    pub page: usize,
    pub bbox_mm: BBox,
}

/// Une ligne de texte mesurée dans le rendu (items texte fusionnés par y).
#[derive(Clone, Debug, Serialize)]
pub struct LineFragment {
    pub page: usize,
    pub bbox_mm: BBox,
}

/// Fragment d'une ligne de tableau (`row = -1` pour l'en-tête).
#[derive(Clone, Debug, Serialize)]
pub struct TableRowFragment {
    pub row: i64,
    pub page: usize,
    pub bbox_mm: BBox,
    pub header: bool,
}

/// Contenu attribué à des blocs sur une page (hors en-tête/pied).
#[derive(Clone, Debug, Serialize)]
pub struct PageContent {
    pub page: usize,
    pub bbox_mm: Option<BBox>,
    pub blocks: Vec<String>,
}

/// Dimensions natives d'une image, lues dans l'asset (pas le rendu).
#[derive(Clone, Debug, Serialize)]
pub struct ImageMeasure {
    pub format: String,
    pub pixel_width: Option<u32>,
    pub pixel_height: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct GlyphMissing {
    pub block: Option<String>,
    pub character: String,
    pub codepoint: String,
}

/// Police de run (M4.5) absente des polices embarquées, localisée au bloc.
#[derive(Clone, Debug, Serialize)]
pub struct RunFontMissing {
    pub block: String,
    pub family: String,
}

/// État des polices embarquées face au document.
#[derive(Clone, Debug, Default, Serialize)]
pub struct FontMeasure {
    pub requested: String,
    pub available: Vec<String>,
    pub missing_family: bool,
    pub glyph_missing: Vec<GlyphMissing>,
    /// Polices demandées par des runs et non embarquées (M4.5).
    #[serde(default)]
    pub missing_run_fonts: Vec<RunFontMissing>,
}

/// Item visuel tronqué par un clip du rendu (bord de colonne/page…).
#[derive(Clone, Debug, Serialize)]
pub struct ClippedItem {
    pub block: String,
    pub page: usize,
    pub bbox_mm: BBox,
    pub clipped_left_mm: f64,
    pub clipped_right_mm: f64,
    pub clipped_top_mm: f64,
    pub clipped_bottom_mm: f64,
}

/// Résultat mesuré d'une mise en page, produit par un backend.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Layout {
    pub pages: usize,
    pub page_width_mm: f64,
    pub page_height_mm: f64,
    /// Fragments par identifiant de bloc, dans l'ordre des pages.
    pub blocks: BTreeMap<String, Vec<Fragment>>,
    /// Lignes de texte par bloc.
    #[serde(default)]
    pub lines: BTreeMap<String, Vec<LineFragment>>,
    /// Lignes de tableau par bloc tableau.
    #[serde(default)]
    pub table_rows: BTreeMap<String, Vec<TableRowFragment>>,
    /// Contenu par page.
    #[serde(default)]
    pub page_content: Vec<PageContent>,
    /// Dimensions natives des images par bloc.
    #[serde(default)]
    pub images: BTreeMap<String, ImageMeasure>,
    /// Polices : famille demandée, disponibles, glyphes absents.
    #[serde(default)]
    pub fonts: FontMeasure,
    /// Items tronqués par un clip.
    #[serde(default)]
    pub clipped: Vec<ClippedItem>,
    /// Zones de notes de bas de page mesurées (M4.7), par bloc ancre.
    #[serde(default)]
    pub notes: Vec<NoteFragment>,
}

/// Zone de note de bas de page mesurée dans le rendu (M4.7) : le bloc
/// porteur, la page et l'emprise du texte de la note en bas de page.
#[derive(Clone, Debug, Serialize)]
pub struct NoteFragment {
    pub block: String,
    pub page: usize,
    pub bbox_mm: BBox,
}

#[derive(Clone, Debug, Serialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: String,
    pub block: Option<String>,
    pub page: Option<usize>,
    pub bbox_mm: Option<BBox>,
    pub measure: Value,
    pub cause: String,
    pub message: String,
    pub fixes: Vec<Fix>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Fix {
    pub id: String,
    pub kind: String,
    pub safe: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<Vec<Value>>,
}

pub fn score(diagnostics: &[Diagnostic]) -> i64 {
    let errors = diagnostics.iter().filter(|d| d.severity == "error").count() as i64;
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == "warning")
        .count() as i64;
    (100 - 25 * errors - 5 * warnings).max(0)
}

/// Largeurs corrigées : réduction proportionnelle des colonnes fixes
/// (même algorithme que le prototype, contrat de parité).
pub fn scaled_widths(widths_mm: &[Option<f64>], available_mm: f64) -> Option<Vec<Option<f64>>> {
    let fixed_total: f64 = widths_mm.iter().flatten().sum();
    if fixed_total <= 0.0 {
        return None;
    }
    let factor = available_mm / fixed_total;
    let mut scaled: Vec<Option<f64>> = widths_mm
        .iter()
        .map(|w| w.map(|x| round1(x * factor)))
        .collect();
    let drift = round1(available_mm - scaled.iter().flatten().sum::<f64>());
    if let Some(w) = scaled.iter_mut().rev().flatten().next() {
        *w = round1(*w + drift);
    }
    Some(scaled)
}

const OVERFLOW_TOLERANCE_MM: f64 = 0.5;
// ---------------------------------------------------------------- catalogue

/// Entrée du catalogue de diagnostics (spec §8 + BLOCK_NOT_MEASURED moteur).
#[derive(Clone, Debug, Serialize)]
pub struct DiagnosticInfo {
    pub code: &'static str,
    pub severity: &'static str,
    pub family: &'static str,
    /// Correction automatique sûre disponible (★ spec).
    pub safe_fix: bool,
    /// Source de la mesure : rendu, modèle, asset ou polices.
    pub source: &'static str,
    pub summary: &'static str,
    pub measure: &'static str,
    pub correction: &'static str,
}

macro_rules! info {
    ($code:literal, $sev:literal, $fam:literal, $safe:literal, $src:literal, $sum:literal, $meas:literal, $corr:literal) => {
        DiagnosticInfo {
            code: $code,
            severity: $sev,
            family: $fam,
            safe_fix: $safe,
            source: $src,
            summary: $sum,
            measure: $meas,
            correction: $corr,
        }
    };
}

pub const DIAGNOSTIC_CATALOGUE: &[DiagnosticInfo] = &[
    info!(
        "TABLE_OVERFLOW_X",
        "error",
        "débordements",
        true,
        "rendu",
        "Tableau plus large que sa zone utile (page, colonne ou cellule)",
        "overflow_mm, table_width_mm, text_width_mm, declared_columns_mm",
        "Réduire proportionnellement les colonnes fixes (sûr) ou section paysage (suggéré)"
    ),
    info!(
        "TEXT_OVERFLOW",
        "error",
        "débordements",
        true,
        "rendu",
        "Ligne de texte qui dépasse sa zone (page, colonne ou cellule)",
        "overflow_mm, line_width_mm, available_width_mm",
        "Autoriser la coupure des mots longs (allow_breaks, sûr)"
    ),
    info!(
        "BLOCK_CLIPPED",
        "error",
        "débordements",
        false,
        "rendu",
        "Contenu coupé par un bord de page ou de colonne",
        "clipped_mm par côté, page_width_mm, page_height_mm",
        "Réduire le bloc ou le déplacer (suggéré, patch fourni quand il est évident)"
    ),
    info!(
        "HEADING_ORPHAN",
        "error",
        "pagination",
        true,
        "rendu",
        "Titre seul en bas de page, séparé de son contenu",
        "heading_page, next_block, next_block_page",
        "Réactiver keep_with_next ou insérer un saut avant le titre (sûr)"
    ),
    info!(
        "WIDOW_ORPHAN_LINES",
        "warning",
        "pagination",
        true,
        "rendu",
        "Ligne isolée en haut (veuve) ou en bas (orpheline) de page",
        "kind, lines_total, lines_on_first_page, lines_on_last_page",
        "Réactiver widow_orphan_control, sinon keep_together (sûr)"
    ),
    info!(
        "TABLE_HEADER_NOT_REPEATED",
        "warning",
        "pagination",
        true,
        "rendu + modèle",
        "Tableau coupé entre pages sans en-tête répété",
        "table_pages, repeat_header",
        "Activer repeat_header (sûr)"
    ),
    info!(
        "TABLE_ROW_SPLIT",
        "warning",
        "pagination",
        true,
        "rendu",
        "Ligne de tableau coupée entre deux pages",
        "row, pages, fragment_heights_mm",
        "Interdire la coupure des lignes (row_breakable=false, sûr)"
    ),
    info!(
        "COLUMN_IMBALANCE",
        "warning",
        "qualité",
        true,
        "rendu",
        "Colonnes très déséquilibrées en fin de bloc/section",
        "column_heights_mm, imbalance_mm, imbalance_ratio",
        "Placer/déplacer le saut de colonne au point d'équilibre mesuré (sûr)"
    ),
    info!(
        "PAGE_NEARLY_EMPTY",
        "warning",
        "pagination",
        false,
        "rendu",
        "Page presque vide, souvent un saut en trop",
        "content_height_mm, content_ratio_percent, blocks",
        "Retirer le saut de page en trop (suggéré, patch fourni)"
    ),
    info!(
        "IMAGE_TOO_LARGE",
        "error",
        "débordements",
        true,
        "rendu",
        "Image plus large que sa zone utile (page, colonne ou cellule)",
        "overflow_mm, image_width_mm, text_width_mm, declared_width_mm",
        "Réduire à la largeur utile (sûr)"
    ),
    info!(
        "IMAGE_LOW_RESOLUTION",
        "warning",
        "qualité",
        false,
        "asset + rendu",
        "Résolution effective insuffisante pour l'impression (< 150 dpi)",
        "effective_dpi, pixel_width, pixel_height, displayed_width_mm, threshold_dpi",
        "Réduire la taille affichée ou fournir un asset plus grand (suggéré, patch fourni)"
    ),
    info!(
        "CONTRAST_TOO_LOW",
        "warning",
        "qualité",
        false,
        "modèle (thème + runs + fonds de cellule)",
        "Contraste texte/fond sous le seuil WCAG AA (jetons du thème, couleurs de run et fonds explicites de cellule/colonne, fond effectif)",
        "pair, foreground, background, ratio, threshold (+ size_pt, large_text pour un run)",
        "Ajuster le jeton, la couleur de run ou le fond fautif jusqu'au seuil (suggéré, patch fourni quand adressable)"
    ),
    info!(
        "FONT_MISSING",
        "error",
        "qualité",
        false,
        "polices embarquées",
        "Police demandée introuvable (thème ou run), repli utilisé par le moteur",
        "requested, available, fallback, scope (theme|run)",
        "Choisir une police embarquée (suggéré, patch fourni)"
    ),
    info!(
        "GLYPH_MISSING",
        "error",
        "qualité",
        false,
        "polices embarquées",
        "Caractère absent de toutes les polices embarquées",
        "character, codepoint, requested_font",
        "Remplacer le caractère ou fournir une police qui le couvre (suggéré)"
    ),
    info!(
        "TOC_STALE",
        "warning",
        "qualité",
        true,
        "modèle + rendu",
        "Instantané de sommaire ou de table des figures/tableaux divergent des titres/légendes et pages réels",
        "expected_entries, actual_entries, mismatches (+ list_kind pour une table des légendes)",
        "Régénérer les entrées depuis le rendu (sûr)"
    ),
    info!(
        "LINK_BROKEN",
        "warning",
        "qualité",
        false,
        "modèle",
        "Lien interne ou renvoi croisé vers une cible inexistant ou non numérotée",
        "target (+ kind: cross_ref, ref_kind, reason pour un renvoi)",
        "Corriger la cible, numéroter la légende visée ou retirer le lien/renvoi (suggéré)"
    ),
    info!(
        "VARIABLE_UNRESOLVED",
        "error",
        "champs",
        false,
        "modèle (variables, valeurs, conditions)",
        "Variable ou champ non résolu : requise manquante, type incorrect, format incompatible, expression ou condition en échec (M4.8)",
        "variable, reason, expected, received, path",
        "Fournir la valeur (values ou enregistrement), déclarer un défaut, ou corriger le type/format (suggéré)"
    ),
    info!(
        "BLOCK_NOT_MEASURED",
        "warning",
        "moteur",
        false,
        "rendu",
        "Bloc non retrouvé dans le rendu, géométrie non vérifiée",
        "—",
        "Vérifier le bloc ; signaler un bug moteur si le bloc est visible"
    ),
];

pub const DIAGNOSTIC_CODES: [&str; 18] = [
    "TABLE_OVERFLOW_X",
    "TEXT_OVERFLOW",
    "BLOCK_CLIPPED",
    "HEADING_ORPHAN",
    "WIDOW_ORPHAN_LINES",
    "TABLE_HEADER_NOT_REPEATED",
    "TABLE_ROW_SPLIT",
    "COLUMN_IMBALANCE",
    "PAGE_NEARLY_EMPTY",
    "IMAGE_TOO_LARGE",
    "IMAGE_LOW_RESOLUTION",
    "CONTRAST_TOO_LOW",
    "FONT_MISSING",
    "GLYPH_MISSING",
    "TOC_STALE",
    "LINK_BROKEN",
    "VARIABLE_UNRESOLVED",
    "BLOCK_NOT_MEASURED",
];

/// Le texte justifié déborde mesuré jusqu'à ~0,7 mm (espace finale) :
/// tolérance plus large pour ne pas créer de faux TEXT_OVERFLOW.
const TEXT_OVERFLOW_TOLERANCE_MM: f64 = 1.2;
pub const IMAGE_MIN_DPI: f64 = 150.0;

fn fix(id: &str, kind: &str, safe: bool, patch: Option<Vec<Value>>) -> Fix {
    Fix {
        id: id.into(),
        kind: kind.into(),
        safe,
        patch,
    }
}

fn update_block_patch(block: &str, fields: Value) -> Vec<Value> {
    vec![json!({"op": "update_block", "block": block, "fields": fields})]
}

/// Diagnostics VARIABLE_UNRESOLVED depuis les erreurs de résolution
/// (M4.8), localisés au bloc et à la page mesurée quand ils existent.
pub fn field_diagnostics(issues: &[crate::fields::FieldIssue], layout: &Layout) -> Vec<Diagnostic> {
    issues
        .iter()
        .map(|issue| Diagnostic {
            code: "VARIABLE_UNRESOLVED".into(),
            severity: "error".into(),
            block: issue.block.clone(),
            page: issue
                .block
                .as_ref()
                .and_then(|id| layout.blocks.get(id))
                .and_then(|f| f.first())
                .map(|f| f.page),
            bbox_mm: issue
                .block
                .as_ref()
                .and_then(|id| layout.blocks.get(id))
                .and_then(|f| f.first())
                .map(|f| f.bbox_mm.rounded()),
            measure: json!({
                "variable": issue.variable,
                "reason": issue.reason,
                "expected": issue.expected,
                "received": issue.received,
                "path": issue.path,
            }),
            cause: issue.reason.clone(),
            message: issue.message.clone(),
            fixes: vec![fix("provide_variable_value", "suggest", false, None)],
        })
        .collect()
}

/// Audit complet M2 : catalogue §8 entier. Géométrie depuis le rendu,
/// contraste/police/sommaire depuis le modèle et les polices embarquées.
pub fn audit(doc: &Document, layout: &Layout) -> Vec<Diagnostic> {
    // Champs et variables (M4.8) : l'audit géométrique porte sur le
    // document résolu (celui du rendu : placeholders substitués, blocs
    // conditionnels faux retirés), les erreurs de résolution deviennent
    // des diagnostics VARIABLE_UNRESOLVED localisés.
    let resolved = crate::fields::resolve_document(doc, &crate::fields::ResolveOptions::default());
    let field_issues = resolved.issues.clone();
    let doc = &resolved.document;
    let mut diagnostics = field_diagnostics(&field_issues, layout);
    let margins = doc.page.margins_mm;
    let right_limit = doc.page.dims_mm().0 - margins.right;
    let available = doc.page.text_width_mm();
    let blocks = doc.iter_blocks();
    let ids: HashSet<&str> = blocks.iter().map(|b| b.id.as_str()).collect();
    let parents = doc.columns_parents();
    // Largeur utile et fond hérités (colonnes, cellules) par bloc, M4.6.
    let contexts = doc.block_contexts(&doc.theme.resolve());
    // Légendes numérotées (M4.7), pour les renvois croisés.
    let captions = doc.resolved_captions();
    let mut text_overflow_blocks: HashSet<String> = HashSet::new();
    // Colonnes de page par bloc (section), pour TEXT_OVERFLOW/COLUMN_IMBALANCE.
    let mut section_columns: HashMap<String, u8> = HashMap::new();
    for section in &doc.sections {
        if let Some(columns) = section.columns.filter(|c| *c > 1) {
            fn mark(blocks: &[&Block], columns: u8, out: &mut HashMap<String, u8>) {
                for b in blocks {
                    out.insert(b.id.clone(), columns);
                    mark(&b.child_blocks(), columns, out);
                }
            }
            mark(
                &section.blocks.iter().collect::<Vec<_>>(),
                columns,
                &mut section_columns,
            );
        }
    }

    for (index, block) in blocks.iter().enumerate() {
        let fragments = layout.blocks.get(&block.id);
        match &block.kind {
            BlockKind::Table {
                columns,
                header,
                repeat_header,
                row_breakable,
                ..
            } => {
                let Some(fragments) = fragments.filter(|f| !f.is_empty()) else {
                    diagnostics.push(not_measured(&block.id, "tableau"));
                    continue;
                };
                // Fragment le plus large : même choix que le prototype pour un
                // tableau coupé entre pages.
                let frag = fragments
                    .iter()
                    .max_by(|a, b| a.bbox_mm.width.total_cmp(&b.bbox_mm.width))
                    .unwrap();
                // Largeur utile héritée (M4.6) : page, colonne ou cellule.
                let context = contexts.get(&block.id);
                let available_here = context.map(|c| c.available_width_mm).unwrap_or(available);
                // Au niveau page, mesure historique par le bord droit
                // (parité prototype 26,1 mm) ; en colonne/cellule, par
                // la largeur utile, demi-filet déduit comme au bord.
                let overflow_right = if context.map(|c| c.in_cell).unwrap_or(false)
                    || (available_here - available).abs() > 0.01
                {
                    frag.bbox_mm.width - available_here - 0.12
                } else {
                    frag.bbox_mm.right() - right_limit
                };
                let overflow_left = margins.left - frag.bbox_mm.x;
                let overflow = overflow_right.max(overflow_left);
                if overflow > OVERFLOW_TOLERANCE_MM {
                    let widths: Vec<Option<f64>> =
                        columns.iter().map(|c| parse_width_mm(&c.width)).collect();
                    let declared: f64 = widths.iter().flatten().sum();
                    let patch = scaled_widths(&widths, available_here).map(|scaled| {
                        scaled
                            .iter()
                            .enumerate()
                            .filter_map(|(i, w)| {
                                w.map(|w| {
                                    json!({"op": "set_table_column_width", "block": block.id,
                                           "column": i, "width": format!("{}mm", trim_num(w))})
                                })
                            })
                            .collect::<Vec<_>>()
                    });
                    let side = if overflow_right >= overflow_left {
                        "à droite"
                    } else {
                        "à gauche"
                    };
                    diagnostics.push(Diagnostic {
                        code: "TABLE_OVERFLOW_X".into(),
                        severity: "error".into(),
                        block: Some(block.id.clone()),
                        page: Some(frag.page),
                        bbox_mm: Some(frag.bbox_mm.rounded()),
                        measure: json!({
                            "overflow_mm": round1(overflow),
                            "table_width_mm": round1(frag.bbox_mm.width),
                            "text_width_mm": round1(available_here),
                            "available_width_mm": round1(available_here),
                            "declared_columns_mm": round1(declared),
                        }),
                        cause: "declared_columns_exceed_text_width".into(),
                        message: format!(
                            "Le tableau « {} » dépasse sa zone utile de {} mm {} (mesuré sur le rendu, page {}).",
                            block.id,
                            fmt_mm_fr(overflow),
                            side,
                            frag.page
                        ),
                        fixes: vec![
                            Fix {
                                id: "scale_columns_to_text_width".into(),
                                kind: "auto".into(),
                                safe: true,
                                patch,
                            },
                            Fix {
                                id: "landscape_section".into(),
                                kind: "suggest".into(),
                                safe: false,
                                patch: None,
                            },
                        ],
                    });
                }
                // En-tête non répété : tableau coupé entre pages, repeat off.
                let table_pages: Vec<usize> = {
                    let mut pages: Vec<usize> = fragments.iter().map(|f| f.page).collect();
                    pages.sort_unstable();
                    pages.dedup();
                    pages
                };
                if !header.is_empty() && table_pages.len() > 1 && !repeat_header {
                    diagnostics.push(Diagnostic {
                        code: "TABLE_HEADER_NOT_REPEATED".into(),
                        severity: "warning".into(),
                        block: Some(block.id.clone()),
                        page: table_pages.get(1).copied(),
                        bbox_mm: fragments
                            .iter()
                            .find(|f| Some(f.page) == table_pages.get(1).copied())
                            .map(|f| f.bbox_mm.rounded()),
                        measure: json!({
                            "table_pages": table_pages,
                            "repeat_header": false,
                        }),
                        cause: "repeat_header_disabled_on_split_table".into(),
                        message: format!(
                            "Le tableau « {} » est coupé entre les pages {} sans en-tête répété (mesuré sur le rendu).",
                            block.id,
                            table_pages.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ")
                        ),
                        fixes: vec![fix(
                            "repeat_table_header",
                            "auto",
                            true,
                            Some(update_block_patch(&block.id, json!({"repeat_header": true}))),
                        )],
                    });
                }
                // Lignes coupées entre pages (en-tête répété exclu).
                if let Some(rows) = layout.table_rows.get(&block.id) {
                    let mut by_row: BTreeMap<i64, Vec<&TableRowFragment>> = BTreeMap::new();
                    for row in rows.iter().filter(|r| !r.header) {
                        by_row.entry(row.row).or_default().push(row);
                    }
                    for (row_index, frags) in by_row {
                        let mut pages: Vec<usize> = frags.iter().map(|f| f.page).collect();
                        pages.sort_unstable();
                        pages.dedup();
                        if pages.len() > 1 {
                            let heights: Vec<f64> =
                                frags.iter().map(|f| round1(f.bbox_mm.height)).collect();
                            let fixes = if *row_breakable == Some(false) {
                                vec![fix("shorten_row_content", "suggest", false, None)]
                            } else {
                                vec![fix(
                                    "keep_table_rows_together",
                                    "auto",
                                    true,
                                    Some(update_block_patch(
                                        &block.id,
                                        json!({"row_breakable": false}),
                                    )),
                                )]
                            };
                            diagnostics.push(Diagnostic {
                                code: "TABLE_ROW_SPLIT".into(),
                                severity: "warning".into(),
                                block: Some(block.id.clone()),
                                page: pages.first().copied(),
                                bbox_mm: frags.first().map(|f| f.bbox_mm.rounded()),
                                measure: json!({
                                    "row": row_index,
                                    "pages": pages,
                                    "fragment_heights_mm": heights,
                                }),
                                cause: "row_breaks_across_pages".into(),
                                message: format!(
                                    "La ligne {} du tableau « {} » est coupée entre les pages {} (mesuré sur le rendu).",
                                    row_index + 1,
                                    block.id,
                                    pages.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(" et ")
                                ),
                                fixes,
                            });
                        }
                    }
                }
            }
            BlockKind::Image { width_mm, .. } => {
                if let Some(fragments) = fragments.filter(|f| !f.is_empty()) {
                    let frag = fragments
                        .iter()
                        .max_by(|a, b| a.bbox_mm.width.total_cmp(&b.bbox_mm.width))
                        .unwrap();
                    let available_here = contexts
                        .get(&block.id)
                        .map(|c| c.available_width_mm)
                        .unwrap_or(available);
                    let overflow =
                        (frag.bbox_mm.width - available_here).max(margins.left - frag.bbox_mm.x);
                    if overflow > OVERFLOW_TOLERANCE_MM {
                        let target = round1(available_here);
                        diagnostics.push(Diagnostic {
                            code: "IMAGE_TOO_LARGE".into(),
                            severity: "error".into(),
                            block: Some(block.id.clone()),
                            page: Some(frag.page),
                            bbox_mm: Some(frag.bbox_mm.rounded()),
                            measure: json!({
                                "overflow_mm": round1(overflow),
                                "image_width_mm": round1(frag.bbox_mm.width),
                                "text_width_mm": round1(available_here),
                                "available_width_mm": round1(available_here),
                                "declared_width_mm": width_mm.map(round1),
                            }),
                            cause: "declared_width_exceeds_text_width".into(),
                            message: format!(
                                "L'image « {} » dépasse sa zone utile de {} mm (mesuré sur le rendu, page {}).",
                                block.id,
                                fmt_mm_fr(overflow),
                                frag.page
                            ),
                            fixes: vec![Fix {
                                id: "scale_image_to_text_width".into(),
                                kind: "auto".into(),
                                safe: true,
                                patch: Some(vec![json!({
                                    "op": "update_block", "block": block.id,
                                    "fields": {"width_mm": target}
                                })]),
                            }],
                        });
                    }
                    // Résolution effective : pixels natifs / taille affichée.
                    if let Some(measure) = layout.images.get(&block.id) {
                        if let (Some(px), Some(py)) = (measure.pixel_width, measure.pixel_height) {
                            let dpi_x = px as f64 / (frag.bbox_mm.width / 25.4);
                            let dpi_y = if frag.bbox_mm.height > 0.0 {
                                py as f64 / (frag.bbox_mm.height / 25.4)
                            } else {
                                dpi_x
                            };
                            let dpi = dpi_x.min(dpi_y);
                            if dpi < IMAGE_MIN_DPI {
                                let target_width = round1(px as f64 / IMAGE_MIN_DPI * 25.4);
                                diagnostics.push(Diagnostic {
                                    code: "IMAGE_LOW_RESOLUTION".into(),
                                    severity: "warning".into(),
                                    block: Some(block.id.clone()),
                                    page: Some(frag.page),
                                    bbox_mm: Some(frag.bbox_mm.rounded()),
                                    measure: json!({
                                        "effective_dpi": round1(dpi),
                                        "threshold_dpi": IMAGE_MIN_DPI,
                                        "pixel_width": px,
                                        "pixel_height": py,
                                        "displayed_width_mm": round1(frag.bbox_mm.width),
                                        "displayed_height_mm": round1(frag.bbox_mm.height),
                                        "format": measure.format,
                                    }),
                                    cause: "asset_pixels_too_few_for_display_size".into(),
                                    message: format!(
                                        "L'image « {} » est affichée à {} dpi effectifs ({}×{} px pour {} mm), sous le seuil d'impression de {} dpi.",
                                        block.id,
                                        fmt_mm_fr(dpi),
                                        px,
                                        py,
                                        fmt_mm_fr(frag.bbox_mm.width),
                                        IMAGE_MIN_DPI as i64
                                    ),
                                    fixes: vec![
                                        fix(
                                            "shrink_image_to_150dpi",
                                            "suggest",
                                            false,
                                            Some(update_block_patch(
                                                &block.id,
                                                json!({"width_mm": target_width, "height_mm": null}),
                                            )),
                                        ),
                                        fix("replace_with_larger_asset", "suggest", false, None),
                                    ],
                                });
                            }
                        }
                    }
                }
            }
            BlockKind::Heading { keep_with_next, .. } => {
                // Titre orphelin : le titre finit sur une page, le bloc de
                // contenu suivant commence sur la page d'après. Un saut
                // explicite entre les deux est un choix d'auteur : pas de
                // diagnostic.
                if let Some(fragments) = fragments.filter(|f| !f.is_empty()) {
                    let heading_page = fragments.iter().map(|f| f.page).max().unwrap();
                    let mut next = None;
                    let mut explicit_break = false;
                    for candidate in &blocks[index + 1..] {
                        match candidate.kind {
                            BlockKind::PageBreak | BlockKind::ColumnBreak => {
                                explicit_break = true;
                            }
                            _ => {
                                next = Some(candidate);
                                break;
                            }
                        }
                    }
                    if !explicit_break {
                        if let Some(next) = next {
                            if let Some(next_frags) =
                                layout.blocks.get(&next.id).filter(|f| !f.is_empty())
                            {
                                let next_page = next_frags.iter().map(|f| f.page).min().unwrap();
                                if next_page > heading_page {
                                    let frag = fragments.last().unwrap();
                                    let fixes = if *keep_with_next == Some(false) {
                                        vec![fix(
                                            "keep_heading_with_next",
                                            "auto",
                                            true,
                                            Some(update_block_patch(
                                                &block.id,
                                                json!({"keep_with_next": true}),
                                            )),
                                        )]
                                    } else {
                                        vec![fix(
                                            "page_break_before_heading",
                                            "auto",
                                            true,
                                            Some(vec![json!({
                                                "op": "insert_block",
                                                "before": block.id,
                                                "block": {"id": format!("saut-avant-{}", block.id), "type": "page_break"}
                                            })]),
                                        )]
                                    };
                                    diagnostics.push(Diagnostic {
                                        code: "HEADING_ORPHAN".into(),
                                        severity: "error".into(),
                                        block: Some(block.id.clone()),
                                        page: Some(heading_page),
                                        bbox_mm: Some(frag.bbox_mm.rounded()),
                                        measure: json!({
                                            "heading_page": heading_page,
                                            "next_block": next.id,
                                            "next_block_page": next_page,
                                            "keep_with_next": keep_with_next.unwrap_or(true),
                                        }),
                                        cause: "heading_separated_from_content".into(),
                                        message: format!(
                                            "Le titre « {} » est seul en bas de la page {} ; son contenu commence page {} (mesuré sur le rendu).",
                                            block.id, heading_page, next_page
                                        ),
                                        fixes,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            BlockKind::Paragraph {
                widow_orphan_control,
                keep_together,
                ..
            } => {
                // Veuves/orphelines : lignes mesurées par page.
                if let Some(lines) = layout.lines.get(&block.id).filter(|l| l.len() >= 3) {
                    let mut by_page: BTreeMap<usize, usize> = BTreeMap::new();
                    for line in lines {
                        *by_page.entry(line.page).or_default() += 1;
                    }
                    if by_page.len() > 1 {
                        let total = lines.len();
                        let first_page = *by_page.keys().next().unwrap();
                        let last_page = *by_page.keys().last().unwrap();
                        let first_count = by_page[&first_page];
                        let last_count = by_page[&last_page];
                        let mut kinds: Vec<(&str, usize, usize)> = Vec::new();
                        if first_count == 1 {
                            kinds.push(("orphan", first_page, first_count));
                        }
                        if last_count == 1 {
                            kinds.push(("widow", last_page, last_count));
                        }
                        for (kind, page, count) in kinds {
                            let label = if kind == "widow" {
                                "une ligne veuve en haut"
                            } else {
                                "une ligne orpheline en bas"
                            };
                            let fixes = if *widow_orphan_control == Some(false) {
                                vec![fix(
                                    "enable_widow_orphan_control",
                                    "auto",
                                    true,
                                    Some(update_block_patch(
                                        &block.id,
                                        json!({"widow_orphan_control": true}),
                                    )),
                                )]
                            } else if *keep_together != Some(true) {
                                vec![fix(
                                    "keep_paragraph_together",
                                    "auto",
                                    true,
                                    Some(update_block_patch(
                                        &block.id,
                                        json!({"keep_together": true}),
                                    )),
                                )]
                            } else {
                                vec![fix("reflow_paragraph", "suggest", false, None)]
                            };
                            diagnostics.push(Diagnostic {
                                code: "WIDOW_ORPHAN_LINES".into(),
                                severity: "warning".into(),
                                block: Some(block.id.clone()),
                                page: Some(page),
                                bbox_mm: fragments
                                    .and_then(|f| f.iter().find(|f| f.page == page))
                                    .map(|f| f.bbox_mm.rounded()),
                                measure: json!({
                                    "kind": kind,
                                    "lines_total": total,
                                    "lines_on_first_page": first_count,
                                    "lines_on_last_page": last_count,
                                    "lines_on_page": count,
                                }),
                                cause: "single_line_separated_from_paragraph".into(),
                                message: format!(
                                    "Le paragraphe « {} » laisse {} de la page {} ({} lignes au total, mesuré sur le rendu).",
                                    block.id, label, page, total
                                ),
                                fixes,
                            });
                        }
                    }
                }
            }
            BlockKind::Columns {
                count: columns,
                gutter_mm,
                blocks: inner,
            } => {
                if let Some(diagnostic) = column_imbalance(
                    &block.id,
                    inner,
                    *columns,
                    gutter_mm.unwrap_or(8.0),
                    layout,
                    fragments,
                    margins.left,
                    available,
                ) {
                    diagnostics.push(diagnostic);
                }
            }
            // Sommaire automatique sans instantané : toujours frais.
            BlockKind::Toc {
                depth,
                entries: Some(entries),
                ..
            } => {
                let depth = depth.unwrap_or(3);
                let actual: Vec<Value> = blocks
                    .iter()
                    .filter_map(|b| match &b.kind {
                        BlockKind::Heading { level, .. } if *level <= depth => {
                            let page = layout
                                .blocks
                                .get(&b.id)
                                .and_then(|f| f.first())
                                .map(|f| f.page)?;
                            Some(json!({
                                "block": b.id,
                                "title": b.plain_text(),
                                "page": page,
                            }))
                        }
                        _ => None,
                    })
                    .collect();
                let expected: Vec<Value> = entries
                    .iter()
                    .map(|e| json!({"block": e.block, "title": e.title, "page": e.page}))
                    .collect();
                if expected != actual {
                    let mismatches = expected
                        .iter()
                        .zip(actual.iter())
                        .filter(|(e, a)| e != a)
                        .count()
                        + expected.len().abs_diff(actual.len());
                    diagnostics.push(Diagnostic {
                            code: "TOC_STALE".into(),
                            severity: "warning".into(),
                            block: Some(block.id.clone()),
                            page: fragments.and_then(|f| f.first()).map(|f| f.page),
                            bbox_mm: fragments
                                .and_then(|f| f.first())
                                .map(|f| f.bbox_mm.rounded()),
                            measure: json!({
                                "expected_entries": expected,
                                "actual_entries": actual.clone(),
                                "mismatches": mismatches,
                            }),
                            cause: "toc_snapshot_diverges_from_render".into(),
                            message: format!(
                                "Le sommaire « {} » est périmé : {} entrée(s) divergent des titres et pages du rendu.",
                                block.id, mismatches
                            ),
                            fixes: vec![fix(
                                "regenerate_toc_entries",
                                "auto",
                                true,
                                Some(update_block_patch(
                                    &block.id,
                                    json!({"entries": actual}),
                                )),
                            )],
                        });
                }
            }
            // Table des figures/tableaux avec instantané (M4.7) : même
            // logique que le sommaire, entrées = légendes numérotées.
            BlockKind::CaptionList {
                kind,
                entries: Some(entries),
                ..
            } => {
                let list_kind = kind.as_deref().unwrap_or("figures");
                let actual: Vec<Value> = doc
                    .caption_entries(list_kind)
                    .into_iter()
                    .filter_map(|(id, caption)| {
                        let page = layout
                            .blocks
                            .get(&id)
                            .and_then(|f| f.first())
                            .map(|f| f.page)?;
                        Some(json!({
                            "block": id,
                            "title": caption.full_text(),
                            "page": page,
                        }))
                    })
                    .collect();
                let expected: Vec<Value> = entries
                    .iter()
                    .map(|e| json!({"block": e.block, "title": e.title, "page": e.page}))
                    .collect();
                if expected != actual {
                    let mismatches = expected
                        .iter()
                        .zip(actual.iter())
                        .filter(|(e, a)| e != a)
                        .count()
                        + expected.len().abs_diff(actual.len());
                    diagnostics.push(Diagnostic {
                        code: "TOC_STALE".into(),
                        severity: "warning".into(),
                        block: Some(block.id.clone()),
                        page: fragments.and_then(|f| f.first()).map(|f| f.page),
                        bbox_mm: fragments
                            .and_then(|f| f.first())
                            .map(|f| f.bbox_mm.rounded()),
                        measure: json!({
                            "list_kind": list_kind,
                            "expected_entries": expected,
                            "actual_entries": actual.clone(),
                            "mismatches": mismatches,
                        }),
                        cause: "caption_list_snapshot_diverges_from_render".into(),
                        message: format!(
                            "La table des {} « {} » est périmée : {} entrée(s) divergent des légendes et pages du rendu.",
                            if list_kind == "tables" { "tableaux" } else { "figures" },
                            block.id,
                            mismatches
                        ),
                        fixes: vec![fix(
                            "regenerate_caption_list_entries",
                            "auto",
                            true,
                            Some(update_block_patch(
                                &block.id,
                                json!({"entries": actual}),
                            )),
                        )],
                    });
                }
            }
            _ => {}
        }

        // Débordement de texte : lignes mesurées hors zone (page/colonne).
        if matches!(
            block.kind,
            BlockKind::Heading { .. }
                | BlockKind::Paragraph { .. }
                | BlockKind::List { .. }
                | BlockKind::Callout { .. }
                | BlockKind::CaptionList { .. }
                | BlockKind::Endnotes { .. }
        ) {
            if let Some(lines) = layout.lines.get(&block.id) {
                // Retraits du paragraphe (M4.5) : la zone utile se
                // réduit ; un retrait négatif l'élargit volontairement
                // (BLOCK_CLIPPED garde le bord de page).
                let (indent_left, indent_right) = match &block.kind {
                    BlockKind::Paragraph {
                        indent_left_mm,
                        indent_right_mm,
                        hanging_indent_mm,
                        ..
                    } => (
                        indent_left_mm.unwrap_or(0.0) + hanging_indent_mm.unwrap_or(0.0),
                        indent_right_mm.unwrap_or(0.0),
                    ),
                    _ => (0.0, 0.0),
                };
                let mut worst: Option<(f64, &LineFragment, f64)> = None;
                for line in lines {
                    let (limit_right, available_width) = line_limit(
                        block,
                        line,
                        &parents,
                        &section_columns,
                        layout,
                        margins.left,
                        right_limit,
                        available,
                    );
                    // En cellule (M4.6), la zone utile est la largeur
                    // intérieure de la cellule : une ligne plus large
                    // qu'elle déborde, même loin du bord de page.
                    let cell_context = contexts.get(&block.id).filter(|c| c.in_cell);
                    let (overflow, available_width) = match cell_context {
                        Some(context) => {
                            let usable =
                                (context.available_width_mm - indent_left - indent_right).max(0.0);
                            (line.bbox_mm.width - usable, usable)
                        }
                        None => (
                            line.bbox_mm.right() - (limit_right - indent_right),
                            (available_width - indent_left - indent_right).max(0.0),
                        ),
                    };
                    if overflow > TEXT_OVERFLOW_TOLERANCE_MM
                        && worst.map(|(w, _, _)| overflow > w).unwrap_or(true)
                    {
                        worst = Some((overflow, line, available_width));
                    }
                }
                if let Some((overflow, line, available_width)) = worst {
                    text_overflow_blocks.insert(block.id.clone());
                    let allow_breaks = match &block.kind {
                        BlockKind::Heading { allow_breaks, .. }
                        | BlockKind::Paragraph { allow_breaks, .. }
                        | BlockKind::List { allow_breaks, .. }
                        | BlockKind::Callout { allow_breaks, .. } => *allow_breaks,
                        _ => None,
                    };
                    let fixes = if allow_breaks == Some(true)
                        || matches!(
                            block.kind,
                            BlockKind::CaptionList { .. } | BlockKind::Endnotes { .. }
                        ) {
                        vec![fix("shorten_long_word", "suggest", false, None)]
                    } else {
                        vec![fix(
                            "allow_word_breaks",
                            "auto",
                            true,
                            Some(update_block_patch(&block.id, json!({"allow_breaks": true}))),
                        )]
                    };
                    diagnostics.push(Diagnostic {
                        code: "TEXT_OVERFLOW".into(),
                        severity: "error".into(),
                        block: Some(block.id.clone()),
                        page: Some(line.page),
                        bbox_mm: Some(line.bbox_mm.rounded()),
                        measure: json!({
                            "overflow_mm": round1(overflow),
                            "line_width_mm": round1(line.bbox_mm.width),
                            "available_width_mm": round1(available_width),
                        }),
                        cause: "unbreakable_text_exceeds_line_width".into(),
                        message: format!(
                            "Une ligne du bloc « {} » dépasse sa zone de {} mm (mesuré sur le rendu, page {}).",
                            block.id,
                            fmt_mm_fr(overflow),
                            line.page
                        ),
                        fixes,
                    });
                }
            }
        }

        // Contenu coupé : fragment hors page ou clip du rendu.
        if !matches!(
            block.kind,
            BlockKind::Table { .. } | BlockKind::Columns { .. } | BlockKind::Toc { .. }
        ) {
            let mut clipped_sides: Option<(usize, BBox, f64, f64, f64, f64)> = None;
            if let Some(fragments) = fragments {
                for frag in fragments {
                    let left = (-frag.bbox_mm.x).max(0.0);
                    let right = (frag.bbox_mm.right() - layout.page_width_mm).max(0.0);
                    let top = (-frag.bbox_mm.y).max(0.0);
                    let bottom = (frag.bbox_mm.bottom() - layout.page_height_mm).max(0.0);
                    // Image trop large horizontalement : IMAGE_TOO_LARGE dit déjà.
                    let horizontal_only =
                        top <= OVERFLOW_TOLERANCE_MM && bottom <= OVERFLOW_TOLERANCE_MM;
                    if matches!(block.kind, BlockKind::Image { .. }) && horizontal_only {
                        continue;
                    }
                    // Débordement de texte déjà signalé : même défaut.
                    if text_overflow_blocks.contains(&block.id) && horizontal_only {
                        continue;
                    }
                    if left.max(right).max(top).max(bottom) > OVERFLOW_TOLERANCE_MM {
                        clipped_sides = Some((frag.page, frag.bbox_mm, left, right, top, bottom));
                    }
                }
            }
            for item in layout.clipped.iter().filter(|c| c.block == block.id) {
                // Même défaut que TEXT_OVERFLOW : ne pas compter deux fois.
                if text_overflow_blocks.contains(&block.id) {
                    continue;
                }
                // Crop d'image voulu (largeur + hauteur imposées) : pas un défaut.
                if let BlockKind::Image {
                    width_mm: Some(_),
                    height_mm: Some(_),
                    ..
                } = block.kind
                {
                    continue;
                }
                let amount = item
                    .clipped_left_mm
                    .max(item.clipped_right_mm)
                    .max(item.clipped_top_mm)
                    .max(item.clipped_bottom_mm);
                if amount > OVERFLOW_TOLERANCE_MM && clipped_sides.is_none() {
                    clipped_sides = Some((
                        item.page,
                        item.bbox_mm,
                        item.clipped_left_mm,
                        item.clipped_right_mm,
                        item.clipped_top_mm,
                        item.clipped_bottom_mm,
                    ));
                }
            }
            if let Some((page, bbox, left, right, top, bottom)) = clipped_sides {
                let amount = left.max(right).max(top).max(bottom);
                let fixes = match &block.kind {
                    BlockKind::Image { .. } => vec![fix(
                        "fit_image_to_text_height",
                        "suggest",
                        false,
                        Some(update_block_patch(
                            &block.id,
                            json!({
                                "height_mm": round1(doc.page.text_height_mm()),
                                "width_mm": null,
                            }),
                        )),
                    )],
                    _ => vec![fix("shrink_or_move_block", "suggest", false, None)],
                };
                diagnostics.push(Diagnostic {
                    code: "BLOCK_CLIPPED".into(),
                    severity: "error".into(),
                    block: Some(block.id.clone()),
                    page: Some(page),
                    bbox_mm: Some(bbox.rounded()),
                    measure: json!({
                        "clipped_mm": round1(amount),
                        "clipped_left_mm": round1(left),
                        "clipped_right_mm": round1(right),
                        "clipped_top_mm": round1(top),
                        "clipped_bottom_mm": round1(bottom),
                        "page_width_mm": round1(layout.page_width_mm),
                        "page_height_mm": round1(layout.page_height_mm),
                    }),
                    cause: "content_extends_beyond_page_or_clip".into(),
                    message: format!(
                        "Le bloc « {} » est coupé de {} mm par un bord (mesuré sur le rendu, page {}).",
                        block.id,
                        fmt_mm_fr(amount),
                        page
                    ),
                    fixes,
                });
            }
        }

        // Liens internes et renvois croisés cassés (M4.7), dans tous
        // les runs du bloc, notes comprises pour les liens.
        for run in block_runs(block) {
            if let Some(cross_ref) = &run.cross_ref {
                let target = cross_ref.target.as_str();
                let ref_kind = cross_ref.kind();
                let target_block = blocks.iter().find(|b| b.id == target);
                let reason = match target_block {
                    None => Some("cross_ref_target_missing"),
                    Some(target_block) => match ref_kind {
                        "label" | "label_page" => {
                            if captions.contains_key(target) {
                                None
                            } else {
                                Some("cross_ref_target_not_numbered")
                            }
                        }
                        "text" => {
                            let has_text = match &target_block.kind {
                                BlockKind::Heading { .. } => {
                                    !target_block.plain_text().trim().is_empty()
                                }
                                BlockKind::Image { .. } | BlockKind::Table { .. } => {
                                    caption_fields(target_block)
                                        .and_then(|(caption, ..)| caption)
                                        .map(|c| !c.trim().is_empty())
                                        .unwrap_or(false)
                                }
                                _ => false,
                            };
                            if has_text {
                                None
                            } else {
                                Some("cross_ref_target_without_text")
                            }
                        }
                        _ => None,
                    },
                };
                if let Some(reason) = reason {
                    let detail = match reason {
                        "cross_ref_target_missing" => "ne vise aucun bloc".to_string(),
                        "cross_ref_target_not_numbered" => {
                            format!("vise « {target} », sans légende numérotée")
                        }
                        _ => format!("vise « {target} », sans texte de titre ni de légende"),
                    };
                    diagnostics.push(Diagnostic {
                        code: "LINK_BROKEN".into(),
                        severity: "warning".into(),
                        block: Some(block.id.clone()),
                        page: fragments.and_then(|f| f.first()).map(|f| f.page),
                        bbox_mm: fragments
                            .and_then(|f| f.first())
                            .map(|f| f.bbox_mm.rounded()),
                        measure: json!({
                            "target": target,
                            "kind": "cross_ref",
                            "ref_kind": ref_kind,
                            "reason": reason,
                        }),
                        cause: reason.into(),
                        message: format!(
                            "Le renvoi croisé ({ref_kind}) du bloc « {} » {detail}.",
                            block.id
                        ),
                        fixes: vec![fix("fix_or_remove_cross_ref", "suggest", false, None)],
                    });
                }
            }
            if let Some(link) = &run.link {
                if let Some(target) = link.strip_prefix('#') {
                    if !ids.contains(target) {
                        diagnostics.push(Diagnostic {
                            code: "LINK_BROKEN".into(),
                            severity: "warning".into(),
                            block: Some(block.id.clone()),
                            page: fragments.and_then(|f| f.first()).map(|f| f.page),
                            bbox_mm: fragments
                                .and_then(|f| f.first())
                                .map(|f| f.bbox_mm.rounded()),
                            measure: json!({"target": target}),
                            cause: "internal_link_target_missing".into(),
                            message: format!(
                                "Le lien interne « #{target} » du bloc « {} » ne vise aucun bloc.",
                                block.id
                            ),
                            fixes: vec![fix("fix_or_remove_link", "suggest", false, None)],
                        });
                    }
                }
            }
        }
    }
    // Sections en colonnes de page : déséquilibre sur la dernière page.
    for section in &doc.sections {
        if let Some(columns) = section.columns.filter(|c| *c > 1) {
            let owner = format!("section:{}", section.id);
            if let Some(diagnostic) = column_imbalance(
                &owner,
                &section.blocks,
                columns,
                8.0,
                layout,
                None,
                margins.left,
                available,
            ) {
                // Le bloc rapporté est le premier bloc de la section.
                let mut diagnostic = diagnostic;
                diagnostic.block = section.blocks.first().map(|b| b.id.clone());
                diagnostics.push(diagnostic);
            }
        }
    }

    // Pages presque vides (hors dernière page courte normale).
    if layout.pages > 1 && !layout.page_content.is_empty() {
        let text_height = doc.page.text_height_mm();
        for page in 1..=layout.pages {
            let content = layout.page_content.iter().find(|c| c.page == page);
            let (height, block_ids): (f64, Vec<String>) = match content {
                Some(c) => (c.bbox_mm.map(|b| b.height).unwrap_or(0.0), c.blocks.clone()),
                None => (0.0, Vec::new()),
            };
            let ratio = if text_height > 0.0 {
                height / text_height
            } else {
                0.0
            };
            let empty = height <= 0.5;
            if empty || (ratio < 0.06 && page < layout.pages) {
                // Saut en trop : entre le contenu d'avant et celui d'après.
                let break_id = find_extra_break(&blocks, layout, page, empty);
                let fixes = match break_id {
                    Some(id) => vec![fix(
                        "remove_extra_page_break",
                        "suggest",
                        false,
                        Some(vec![json!({"op": "delete_block", "block": id})]),
                    )],
                    None => vec![fix("remove_extra_page_break", "suggest", false, None)],
                };
                diagnostics.push(Diagnostic {
                    code: "PAGE_NEARLY_EMPTY".into(),
                    severity: "warning".into(),
                    block: block_ids.first().cloned(),
                    page: Some(page),
                    bbox_mm: content.and_then(|c| c.bbox_mm).map(|b| b.rounded()),
                    measure: json!({
                        "content_height_mm": round1(height),
                        "text_height_mm": round1(text_height),
                        "content_ratio_percent": round1(ratio * 100.0),
                        "blocks": block_ids,
                    }),
                    cause: "page_has_almost_no_content".into(),
                    message: format!(
                        "La page {} est presque vide ({} mm de contenu sur {} mm, mesuré sur le rendu) ; un saut de page est probablement en trop.",
                        page,
                        fmt_mm_fr(height),
                        fmt_mm_fr(text_height)
                    ),
                    fixes,
                });
            }
        }
    }

    // Contraste du thème (modèle, seuils WCAG AA texte normal).
    diagnostics.extend(contrast_diagnostics(doc, layout));

    // Police demandée absente des polices embarquées.
    if layout.fonts.missing_family {
        let fallback = layout
            .fonts
            .available
            .iter()
            .find(|f| f.as_str() == "Libertinus Serif")
            .or_else(|| layout.fonts.available.first())
            .cloned()
            .unwrap_or_else(|| "Libertinus Serif".into());
        let theme = doc.theme.resolve();
        diagnostics.push(Diagnostic {
            code: "FONT_MISSING".into(),
            severity: "error".into(),
            block: None,
            page: None,
            bbox_mm: None,
            measure: json!({
                "requested": layout.fonts.requested,
                "available": layout.fonts.available,
                "fallback": fallback,
                "scope": "theme",
            }),
            cause: "requested_font_not_embedded".into(),
            message: format!(
                "La police « {} » n'est pas embarquée ; le rendu utilise un repli du moteur, « {} » est proposée (mesuré sur les polices embarquées).",
                layout.fonts.requested, fallback
            ),
            fixes: vec![fix(
                "use_embedded_font",
                "suggest",
                false,
                Some(vec![theme_patch(&theme, Some(&fallback), None)]),
            )],
        });
    }

    // Polices de run absentes des embarquées (M4.5), localisées au bloc.
    for missing in &layout.fonts.missing_run_fonts {
        let fallback = layout
            .fonts
            .available
            .iter()
            .find(|f| f.as_str() == "Libertinus Serif")
            .or_else(|| layout.fonts.available.first())
            .cloned()
            .unwrap_or_else(|| "Libertinus Serif".into());
        // Patch fourni quand les runs du bloc sont adressables
        // (paragraphe/titre/encadré) : police remplacée par le repli.
        let patch = doc.block(&missing.block).and_then(|block| {
            let runs = match &block.kind {
                BlockKind::Heading { runs, .. }
                | BlockKind::Paragraph { runs, .. }
                | BlockKind::Callout { runs, .. } => runs,
                _ => return None,
            };
            let replaced: Vec<Value> = runs
                .iter()
                .map(|run| {
                    let mut run = run.clone();
                    if run
                        .font
                        .as_deref()
                        .map(|f| f.eq_ignore_ascii_case(&missing.family))
                        .unwrap_or(false)
                    {
                        run.font = Some(fallback.clone());
                    }
                    serde_json::to_value(run).unwrap_or(Value::Null)
                })
                .collect();
            Some(update_block_patch(
                &missing.block,
                json!({"runs": replaced}),
            ))
        });
        diagnostics.push(Diagnostic {
            code: "FONT_MISSING".into(),
            severity: "error".into(),
            block: Some(missing.block.clone()),
            page: layout
                .blocks
                .get(&missing.block)
                .and_then(|f| f.first())
                .map(|f| f.page),
            bbox_mm: layout
                .blocks
                .get(&missing.block)
                .and_then(|f| f.first())
                .map(|f| f.bbox_mm.rounded()),
            measure: json!({
                "requested": missing.family,
                "available": layout.fonts.available,
                "fallback": fallback,
                "scope": "run",
            }),
            cause: "run_font_not_embedded".into(),
            message: format!(
                "La police « {} » demandée par un run du bloc « {} » n'est pas embarquée ; le rendu utilise un repli du moteur, « {} » est proposée (mesuré sur les polices embarquées).",
                missing.family, missing.block, fallback
            ),
            fixes: vec![fix("use_embedded_font", "suggest", false, patch)],
        });
    }

    // Glyphes absents de toutes les polices embarquées.
    for glyph in &layout.fonts.glyph_missing {
        let fixes = match &glyph.block {
            Some(block_id) => vec![fix(
                "replace_missing_glyph",
                "suggest",
                false,
                Some(vec![json!({
                    "op": "replace_text",
                    "block": block_id,
                    "find": glyph.character,
                    "replace": "?",
                })]),
            )],
            None => vec![fix("replace_missing_glyph", "suggest", false, None)],
        };
        diagnostics.push(Diagnostic {
            code: "GLYPH_MISSING".into(),
            severity: "error".into(),
            block: glyph.block.clone(),
            page: glyph
                .block
                .as_ref()
                .and_then(|id| layout.blocks.get(id))
                .and_then(|f| f.first())
                .map(|f| f.page),
            bbox_mm: glyph
                .block
                .as_ref()
                .and_then(|id| layout.blocks.get(id))
                .and_then(|f| f.first())
                .map(|f| f.bbox_mm.rounded()),
            measure: json!({
                "character": glyph.character,
                "codepoint": glyph.codepoint,
                "requested_font": layout.fonts.requested,
            }),
            cause: "glyph_not_covered_by_embedded_fonts".into(),
            message: format!(
                "Le caractère « {} » ({}) n'existe dans aucune police embarquée ; il sortira en blanc ou en boîte.",
                glyph.character, glyph.codepoint
            ),
            fixes,
        });
    }

    // Déduplication stable (même code/bloc/page/message).
    let mut seen: HashSet<String> = HashSet::new();
    diagnostics.retain(|d| {
        seen.insert(format!(
            "{}|{:?}|{:?}|{}",
            d.code, d.block, d.page, d.message
        ))
    });
    diagnostics
}

fn not_measured(block_id: &str, what: &str) -> Diagnostic {
    Diagnostic {
        code: "BLOCK_NOT_MEASURED".into(),
        severity: "warning".into(),
        block: Some(block_id.into()),
        page: None,
        bbox_mm: None,
        measure: json!({}),
        cause: "block_not_found_in_render".into(),
        message: format!(
            "Le {what} « {block_id} » n'a pas été retrouvé dans le rendu ; géométrie non vérifiée."
        ),
        fixes: vec![],
    }
}

fn block_runs(block: &crate::model::Block) -> Vec<crate::model::Run> {
    let mut runs = block_runs_direct(block);
    // Runs des notes (M4.7) : un lien y est refusé en validation,
    // l'audit le signalerait quand même s'il passait.
    let note_runs: Vec<crate::model::Run> = runs
        .iter()
        .flat_map(|run| {
            [&run.footnote, &run.endnote]
                .into_iter()
                .flatten()
                .flat_map(|note| note.runs())
        })
        .collect();
    runs.extend(note_runs);
    runs
}

fn block_runs_direct(block: &crate::model::Block) -> Vec<crate::model::Run> {
    match &block.kind {
        BlockKind::Heading { runs, .. }
        | BlockKind::Paragraph { runs, .. }
        | BlockKind::Callout { runs, .. } => runs.clone(),
        BlockKind::Table { header, rows, .. } => header
            .iter()
            .chain(rows.iter().flatten())
            .flat_map(|c| c.runs())
            .collect(),
        BlockKind::List { items, .. } => {
            fn walk(items: &[crate::model::ListItem], out: &mut Vec<crate::model::Run>) {
                for item in items {
                    out.extend(item.runs());
                    walk(item.children(), out);
                }
            }
            let mut out = Vec::new();
            walk(items, &mut out);
            out
        }
        _ => Vec::new(),
    }
}

/// « 69.6 » et non « 69.6000000001 » ; « 70 » et non « 70.0 » (parité prototype).
pub fn trim_num(v: f64) -> String {
    let s = format!("{:.1}", round1(v));
    s.strip_suffix(".0").map(|x| x.to_string()).unwrap_or(s)
}

// ------------------------------------------------------------------ helpers

/// Limite droite d'une ligne : bande de colonne si le bloc est dans des
/// colonnes (bloc ou section), sinon zone de texte.
#[allow(clippy::too_many_arguments)]
fn line_limit(
    block: &Block,
    line: &LineFragment,
    parents: &HashMap<String, (String, u8, f64)>,
    section_columns: &HashMap<String, u8>,
    layout: &Layout,
    text_left: f64,
    right_limit: f64,
    text_width: f64,
) -> (f64, f64) {
    // Bloc colonnes parent : bandes depuis son fragment de la même page.
    if let Some((parent_id, columns, gutter)) = parents.get(&block.id) {
        if let Some(frag) = layout
            .blocks
            .get(parent_id)
            .and_then(|frags| frags.iter().find(|f| f.page == line.page))
        {
            let count = *columns as usize;
            let band_width = (frag.bbox_mm.width - gutter * (count - 1) as f64) / count as f64;
            for i in 0..count {
                let band_left = frag.bbox_mm.x + i as f64 * (band_width + gutter);
                if line.bbox_mm.x >= band_left - 2.0 && line.bbox_mm.x < band_left + band_width {
                    return (band_left + band_width, band_width);
                }
            }
        }
    }
    if let Some(columns) = section_columns.get(&block.id).copied() {
        let count = columns as usize;
        let gutter = 8.0;
        let band_width = (text_width - gutter * (count - 1) as f64) / count as f64;
        for i in 0..count {
            let band_left = text_left + i as f64 * (band_width + gutter);
            if line.bbox_mm.x >= band_left - 2.0 && line.bbox_mm.x < band_left + band_width {
                return (band_left + band_width, band_width);
            }
        }
    }
    (right_limit, text_width)
}

fn collect_ids(blocks: &[Block], out: &mut Vec<String>) {
    for block in blocks {
        out.push(block.id.clone());
        let children: Vec<Block> = block.child_blocks().into_iter().cloned().collect();
        collect_ids(&children, out);
    }
}

/// Déséquilibre de colonnes mesuré sur la dernière page du bloc/section :
/// hauteurs occupées par bande. Seuils : écart > 15 mm et > 35 % de la
/// colonne la plus haute, hauteur max > 20 mm (évite le bruit des fins
/// de texte courtes, que Typst équilibre déjà).
#[allow(clippy::too_many_arguments)]
fn column_imbalance(
    owner: &str,
    inner: &[Block],
    columns: u8,
    gutter_mm: f64,
    layout: &Layout,
    parent_fragments: Option<&Vec<Fragment>>,
    text_left: f64,
    text_width: f64,
) -> Option<Diagnostic> {
    let count = columns as usize;
    if count < 2 {
        return None;
    }
    let mut inner_ids = Vec::new();
    collect_ids(inner, &mut inner_ids);
    let last_page = inner_ids
        .iter()
        .filter_map(|id| layout.blocks.get(id))
        .flatten()
        .map(|f| f.page)
        .max()?;
    let (area_left, area_width) =
        match parent_fragments.and_then(|frags| frags.iter().find(|f| f.page == last_page)) {
            Some(frag) => (frag.bbox_mm.x, frag.bbox_mm.width),
            None => (text_left, text_width),
        };
    let band_width = (area_width - gutter_mm * (count - 1) as f64) / count as f64;
    if band_width <= 0.0 {
        return None;
    }
    let mut spans: Vec<Option<(f64, f64)>> = vec![None; count];
    let add = |bbox: &BBox, spans: &mut Vec<Option<(f64, f64)>>| {
        let center = bbox.x + bbox.width.min(band_width) / 2.0;
        for (i, span) in spans.iter_mut().enumerate() {
            let band_left = area_left + i as f64 * (band_width + gutter_mm);
            if center >= band_left - 1.0 && center <= band_left + band_width + 1.0 {
                let entry = span.get_or_insert((bbox.y, bbox.bottom()));
                entry.0 = entry.0.min(bbox.y);
                entry.1 = entry.1.max(bbox.bottom());
                break;
            }
        }
    };
    for id in &inner_ids {
        if let Some(lines) = layout.lines.get(id) {
            for line in lines.iter().filter(|l| l.page == last_page) {
                add(&line.bbox_mm, &mut spans);
            }
        } else if let Some(frags) = layout.blocks.get(id) {
            for frag in frags.iter().filter(|f| f.page == last_page) {
                add(&frag.bbox_mm, &mut spans);
            }
        }
    }
    let heights: Vec<f64> = spans
        .iter()
        .map(|s| s.map(|(top, bottom)| bottom - top).unwrap_or(0.0))
        .collect();
    let max_h = heights.iter().copied().fold(0.0, f64::max);
    let min_h = heights.iter().copied().fold(f64::MAX, f64::min);
    let imbalance = max_h - min_h;
    if max_h <= 20.0 || imbalance <= 15.0 || imbalance <= 0.35 * max_h {
        return None;
    }
    // Correction sûre : placer (ou déplacer) le saut de colonne au point
    // qui équilibre les hauteurs mesurées des blocs internes.
    let content_blocks: Vec<&Block> = inner
        .iter()
        .filter(|b| !matches!(b.kind, BlockKind::ColumnBreak))
        .collect();
    let block_height = |b: &Block| -> f64 {
        layout
            .blocks
            .get(&b.id)
            .and_then(|frags| frags.iter().find(|f| f.page == last_page))
            .map(|f| f.bbox_mm.height)
            .unwrap_or(0.0)
    };
    let total_height: f64 = content_blocks.iter().map(|b| block_height(b)).sum();
    let mut best_split: Option<usize> = None;
    let mut best_diff = f64::MAX;
    let mut cumulative = 0.0;
    for (i, b) in content_blocks.iter().enumerate() {
        cumulative += block_height(b);
        if i + 1 < content_blocks.len() {
            let diff = (total_height - 2.0 * cumulative).abs();
            if diff < best_diff {
                best_diff = diff;
                best_split = Some(i + 1);
            }
        }
    }
    let column_break = inner
        .iter()
        .find(|b| matches!(b.kind, BlockKind::ColumnBreak));
    let fixes = match best_split {
        Some(split) if best_diff < imbalance => {
            let mut patch = Vec::new();
            if let Some(break_block) = column_break {
                patch.push(json!({"op": "delete_block", "block": break_block.id}));
            }
            patch.push(json!({
                "op": "insert_block",
                "before": content_blocks[split].id,
                "block": {"id": format!("saut-colonne-{}", owner.trim_start_matches("section:")), "type": "column_break"}
            }));
            vec![fix("rebalance_columns", "auto", true, Some(patch))]
        }
        _ => vec![fix("rebalance_columns", "suggest", false, None)],
    };
    Some(Diagnostic {
        code: "COLUMN_IMBALANCE".into(),
        severity: "warning".into(),
        block: Some(owner.trim_start_matches("section:").to_string()),
        page: Some(last_page),
        bbox_mm: parent_fragments
            .and_then(|frags| frags.iter().find(|f| f.page == last_page))
            .map(|f| f.bbox_mm.rounded()),
        measure: json!({
            "column_heights_mm": heights.iter().map(|h| round1(*h)).collect::<Vec<_>>(),
            "imbalance_mm": round1(imbalance),
            "imbalance_ratio": round1(imbalance / max_h * 100.0) / 100.0,
            "columns": count,
        }),
        cause: "columns_end_at_very_different_heights".into(),
        message: format!(
            "Les colonnes de « {} » finissent très déséquilibrées : {} mm d'écart (hauteurs {} mm, mesuré sur le rendu, page {}).",
            owner.trim_start_matches("section:"),
            fmt_mm_fr(imbalance),
            heights
                .iter()
                .map(|h| fmt_mm_fr(*h))
                .collect::<Vec<_>>()
                .join(" / "),
            last_page
        ),
        fixes,
    })
}

/// Saut de page probablement en trop autour d'une page presque vide.
fn find_extra_break(
    blocks: &[&Block],
    layout: &Layout,
    page: usize,
    empty: bool,
) -> Option<String> {
    let first_page = |b: &Block| {
        layout
            .blocks
            .get(&b.id)
            .and_then(|f| f.iter().map(|f| f.page).min())
    };
    let last_page = |b: &Block| {
        layout
            .blocks
            .get(&b.id)
            .and_then(|f| f.iter().map(|f| f.page).max())
    };
    if empty {
        // Dernier saut entre le contenu d'avant et celui d'après.
        let before = blocks
            .iter()
            .rposition(|b| last_page(b).map(|p| p < page).unwrap_or(false))?;
        let after = blocks
            .iter()
            .position(|b| first_page(b).map(|p| p > page).unwrap_or(false))?;
        blocks[before..after]
            .iter()
            .rev()
            .find(|b| matches!(b.kind, BlockKind::PageBreak))
            .map(|b| b.id.clone())
    } else {
        // Premier saut après le contenu de la page courte.
        let on_page = blocks
            .iter()
            .rposition(|b| last_page(b).map(|p| p == page).unwrap_or(false))?;
        blocks[on_page + 1..]
            .iter()
            .take_while(|b| matches!(b.kind, BlockKind::PageBreak | BlockKind::ColumnBreak))
            .find(|b| matches!(b.kind, BlockKind::PageBreak))
            .map(|b| b.id.clone())
    }
}

/// Patch set_theme préservant les jetons résolus, avec surcharge optionnelle.
fn theme_patch(
    theme: &crate::model::Theme,
    font: Option<&str>,
    token: Option<(&str, String)>,
) -> Value {
    let mut tokens = json!({
        "name": theme.name,
        "text": theme.text,
        "muted": theme.muted,
        "accent": theme.accent,
        "surface": theme.surface,
        "font": font.unwrap_or(&theme.font),
        "body_pt": theme.body_pt,
        "h1_pt": theme.h1_pt,
        "h2_pt": theme.h2_pt,
        "h3_pt": theme.h3_pt,
        "h4_pt": theme.h4_pt,
    });
    if let Some((key, value)) = token {
        tokens[key] = json!(value);
    }
    json!({"op": "set_theme", "theme": tokens})
}

pub fn parse_hex(color: &str) -> Option<(u8, u8, u8)> {
    let hex = color.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    Some((
        u8::from_str_radix(&hex[0..2], 16).ok()?,
        u8::from_str_radix(&hex[2..4], 16).ok()?,
        u8::from_str_radix(&hex[4..6], 16).ok()?,
    ))
}

fn luminance((r, g, b): (u8, u8, u8)) -> f64 {
    let channel = |c: u8| {
        let c = c as f64 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

/// Ratio de contraste WCAG entre deux couleurs #rrggbb.
pub fn contrast_ratio(foreground: &str, background: &str) -> Option<f64> {
    let l1 = luminance(parse_hex(foreground)?);
    let l2 = luminance(parse_hex(background)?);
    let (light, dark) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    Some((light + 0.05) / (dark + 0.05))
}

/// Assombrit (ou éclaircit si le fond est sombre) jusqu'au seuil.
fn adjusted_color(color: &str, background: &str, threshold: f64) -> String {
    let Some((r, g, b)) = parse_hex(color) else {
        return color.to_string();
    };
    let darken = contrast_ratio("#000000", background).unwrap_or(0.0)
        >= contrast_ratio("#ffffff", background).unwrap_or(0.0);
    for step in 0..=20 {
        let factor = step as f64 / 20.0;
        let mix = |c: u8| -> u8 {
            if darken {
                (c as f64 * (1.0 - factor)).round() as u8
            } else {
                (c as f64 + (255.0 - c as f64) * factor).round() as u8
            }
        };
        let candidate = format!("#{:02x}{:02x}{:02x}", mix(r), mix(g), mix(b));
        if contrast_ratio(&candidate, background)
            .map(|ratio| ratio >= threshold)
            .unwrap_or(false)
        {
            return candidate;
        }
    }
    if darken {
        "#000000".into()
    } else {
        "#ffffff".into()
    }
}

/// Paires texte/fond du thème sous le seuil WCAG AA (4,5:1).
fn contrast_diagnostics(doc: &Document, layout: &Layout) -> Vec<Diagnostic> {
    let theme = doc.theme.resolve();
    let pairs: [(&str, &str, &str, &str); 5] = [
        ("text_on_white", "text", &theme.text, "#ffffff"),
        ("muted_on_white", "muted", &theme.muted, "#ffffff"),
        ("accent_on_white", "accent", &theme.accent, "#ffffff"),
        ("white_on_accent", "accent", "#ffffff", &theme.accent),
        ("text_on_surface", "surface", &theme.text, &theme.surface),
    ];
    let threshold = 4.5;
    let mut diagnostics = Vec::new();
    for (pair, token, foreground, background) in pairs {
        let Some(ratio) = contrast_ratio(foreground, background) else {
            continue;
        };
        if ratio >= threshold {
            continue;
        }
        // Le jeton ajusté est celui du thème dans la paire.
        let (adjust_token, adjust_color, against) = if pair == "white_on_accent" {
            ("accent", theme.accent.as_str(), "#ffffff")
        } else if pair == "text_on_surface" {
            ("surface", theme.surface.as_str(), theme.text.as_str())
        } else {
            (token, foreground, background)
        };
        let adjusted = adjusted_color(adjust_color, against, threshold);
        diagnostics.push(Diagnostic {
            code: "CONTRAST_TOO_LOW".into(),
            severity: "warning".into(),
            block: None,
            page: None,
            bbox_mm: None,
            measure: json!({
                "pair": pair,
                "foreground": foreground,
                "background": background,
                "ratio": round1(ratio * 10.0) / 10.0,
                "threshold": threshold,
            }),
            cause: "theme_token_contrast_below_wcag_aa".into(),
            message: format!(
                "Contraste insuffisant ({}) : {} sur {} = {}:1, sous le seuil WCAG AA de 4,5:1 (calculé sur le thème).",
                pair,
                foreground,
                background,
                fmt_mm_fr(ratio)
            ),
            fixes: vec![fix(
                "adjust_theme_token_contrast",
                "suggest",
                false,
                Some(vec![theme_patch(
                    &theme,
                    None,
                    Some((adjust_token, adjusted)),
                )]),
            )],
        });
    }

    // Couleurs de run (M4.5) et fonds de cellule (M4.6) : tout run
    // portant une couleur ou un surlignage explicites est jugé contre
    // son fond effectif (surlignage, présentation de cellule — ligne de
    // titre, zébrage, fond de colonne/cellule —, encadré sur surface,
    // sinon blanc). Un fond explicite de cellule/colonne fait juger
    // aussi les runs sans couleur : texte du thème ou blanc de titre
    // sur fond choisi par l'auteur. Seuil WCAG AA : 4,5:1, ou 3:1 en
    // grand texte (>= 18 pt, ou >= 14 pt gras). Dédupliqué par bloc
    // et paire.
    struct RunCtx {
        run: crate::model::Run,
        background: String,
        default_foreground: String,
        size_pt: f64,
        explicit_background: bool,
    }
    let contexts = doc.block_contexts(&theme);
    let mut seen: HashSet<(String, String, String, i64)> = HashSet::new();
    for block in doc.iter_blocks() {
        let mut ctxs: Vec<RunCtx> = Vec::new();
        let context = contexts.get(&block.id);
        let inherited_background = context
            .and_then(|c| c.background.clone())
            .unwrap_or_else(|| "#ffffff".into());
        let inherited_foreground = context
            .and_then(|c| c.foreground.clone())
            .unwrap_or_else(|| theme.text.clone());
        let inherited_explicit = context.map(|c| c.explicit_background).unwrap_or(false);
        let push_runs = |runs: &[crate::model::Run],
                         background: &str,
                         default_foreground: &str,
                         size_pt: f64,
                         explicit_background: bool,
                         ctxs: &mut Vec<RunCtx>| {
            for run in runs {
                ctxs.push(RunCtx {
                    run: run.clone(),
                    background: background.to_string(),
                    default_foreground: default_foreground.to_string(),
                    size_pt,
                    explicit_background,
                });
            }
        };
        match &block.kind {
            BlockKind::Heading { level, runs, .. } => {
                let size = match level {
                    1 => theme.h1_pt,
                    2 => theme.h2_pt,
                    3 => theme.h3_pt,
                    _ => theme.h4_pt,
                };
                let fg = if *level <= 2 {
                    &theme.accent
                } else {
                    &theme.text
                };
                push_runs(runs, "#ffffff", fg, size, false, &mut ctxs);
            }
            BlockKind::Paragraph { runs, .. } => push_runs(
                runs,
                &inherited_background,
                &inherited_foreground,
                theme.body_pt,
                inherited_explicit,
                &mut ctxs,
            ),
            BlockKind::Callout { kind, runs, .. } => {
                let bg = if kind == "warning" {
                    "#fdf3e3"
                } else {
                    &theme.surface
                };
                push_runs(runs, bg, &theme.text, theme.body_pt, false, &mut ctxs);
            }
            BlockKind::List { items, .. } => {
                fn walk(
                    items: &[crate::model::ListItem],
                    background: &str,
                    foreground: &str,
                    size_pt: f64,
                    explicit_background: bool,
                    ctxs: &mut Vec<RunCtx>,
                ) {
                    for item in items {
                        for run in item.runs() {
                            ctxs.push(RunCtx {
                                run,
                                background: background.to_string(),
                                default_foreground: foreground.to_string(),
                                size_pt,
                                explicit_background,
                            });
                        }
                        walk(
                            item.children(),
                            background,
                            foreground,
                            size_pt,
                            explicit_background,
                            ctxs,
                        );
                    }
                }
                walk(
                    items,
                    &inherited_background,
                    &inherited_foreground,
                    theme.body_pt,
                    inherited_explicit,
                    &mut ctxs,
                );
            }
            BlockKind::Table {
                columns,
                header,
                rows,
                ..
            } => {
                let positions = table_cell_positions(columns, header, rows);
                let row_count = positions.len();
                for row in &positions {
                    for position in row {
                        let presentation =
                            cell_presentation(&theme, block, position, row_count, rows.len());
                        let background = presentation
                            .fill
                            .clone()
                            .unwrap_or_else(|| "#ffffff".into());
                        let foreground = presentation
                            .text_color
                            .clone()
                            .unwrap_or_else(|| theme.text.clone());
                        push_runs(
                            &position.cell.runs(),
                            &background,
                            &foreground,
                            theme.body_pt,
                            presentation.explicit_background,
                            &mut ctxs,
                        );
                    }
                }
            }
            _ => {}
        }
        for ctx in ctxs {
            if ctx.run.color.is_none() && ctx.run.highlight.is_none() && !ctx.explicit_background {
                continue;
            }
            let foreground = ctx
                .run
                .color
                .clone()
                .unwrap_or_else(|| {
                    if ctx.run.link.is_some() && ctx.background == "#ffffff" {
                        theme.accent.clone()
                    } else {
                        ctx.default_foreground.clone()
                    }
                })
                .to_ascii_lowercase();
            let background = ctx
                .run
                .highlight
                .clone()
                .unwrap_or_else(|| ctx.background.clone())
                .to_ascii_lowercase();
            let size_pt = ctx.run.size_pt.unwrap_or(ctx.size_pt);
            let large = size_pt >= 18.0 || (size_pt >= 14.0 && ctx.run.bold);
            let threshold = if large { 3.0 } else { 4.5 };
            let Some(ratio) = contrast_ratio(&foreground, &background) else {
                continue;
            };
            if ratio >= threshold {
                continue;
            }
            let key = (
                block.id.clone(),
                foreground.clone(),
                background.clone(),
                (threshold * 10.0) as i64,
            );
            if !seen.insert(key) {
                continue;
            }
            // Patch suggéré si les runs sont adressables : ajuster la
            // couleur explicite, sinon le surlignage, jusqu'au seuil.
            let patch = match &block.kind {
                BlockKind::Heading { runs, .. }
                | BlockKind::Paragraph { runs, .. }
                | BlockKind::Callout { runs, .. } => {
                    let adjusted_fg = adjusted_color(&foreground, &background, threshold);
                    let adjusted_bg = adjusted_color(&background, &foreground, threshold);
                    let replaced: Vec<Value> = runs
                        .iter()
                        .map(|run| {
                            let mut run = run.clone();
                            if run.color.as_deref().map(str::to_ascii_lowercase)
                                == Some(foreground.clone())
                                && run
                                    .highlight
                                    .as_deref()
                                    .map(str::to_ascii_lowercase)
                                    .unwrap_or_else(|| ctx.background.to_ascii_lowercase())
                                    == background
                            {
                                run.color = Some(adjusted_fg.clone());
                            } else if run.color.is_none()
                                && run.highlight.as_deref().map(str::to_ascii_lowercase)
                                    == Some(background.clone())
                            {
                                run.highlight = Some(adjusted_bg.clone());
                            }
                            serde_json::to_value(run).unwrap_or(Value::Null)
                        })
                        .collect();
                    Some(update_block_patch(&block.id, json!({"runs": replaced})))
                }
                _ => None,
            };
            diagnostics.push(Diagnostic {
                code: "CONTRAST_TOO_LOW".into(),
                severity: "warning".into(),
                block: Some(block.id.clone()),
                page: layout
                    .blocks
                    .get(&block.id)
                    .and_then(|f| f.first())
                    .map(|f| f.page),
                bbox_mm: layout
                    .blocks
                    .get(&block.id)
                    .and_then(|f| f.first())
                    .map(|f| f.bbox_mm.rounded()),
                measure: json!({
                    "pair": if ctx.explicit_background
                        && ctx.run.color.is_none()
                        && ctx.run.highlight.is_none()
                    {
                        "cell_background"
                    } else {
                        "run"
                    },
                    "explicit_background": ctx.explicit_background,
                    "foreground": foreground,
                    "background": background,
                    "ratio": round1(ratio * 10.0) / 10.0,
                    "threshold": threshold,
                    "large_text": large,
                    "size_pt": size_pt,
                }),
                cause: if ctx.explicit_background
                    && ctx.run.color.is_none()
                    && ctx.run.highlight.is_none()
                {
                    "cell_background_contrast_below_wcag_aa".into()
                } else {
                    "run_color_contrast_below_wcag_aa".into()
                },
                message: format!(
                    "Contraste insuffisant dans le bloc « {} » : texte {} sur fond {} = {}:1, sous le seuil WCAG AA de {}:1 (calculé sur la couleur du texte et son fond effectif).",
                    block.id,
                    foreground,
                    background,
                    fmt_mm_fr(ratio),
                    fmt_mm_fr(threshold)
                ),
                fixes: vec![fix(
                    if ctx.explicit_background
                        && ctx.run.color.is_none()
                        && ctx.run.highlight.is_none()
                    {
                        "adjust_cell_background_contrast"
                    } else {
                        "adjust_run_color_contrast"
                    },
                    "suggest",
                    false,
                    patch,
                )],
            });
        }
    }
    diagnostics
}
