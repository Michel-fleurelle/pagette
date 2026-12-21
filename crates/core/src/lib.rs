//! Noyau pagette : modèle, validation, patches, audit, score.
//! Aucune dépendance au backend de rendu ni à un transport (plan §3).
pub mod audit;
pub mod fields;
pub mod model;
pub mod patch;
pub mod validate;

pub use audit::{
    audit, contrast_ratio, score, BBox, ClippedItem, Diagnostic, DiagnosticInfo, Fix, FontMeasure,
    Fragment, GlyphMissing, ImageMeasure, Layout, LineFragment, NoteFragment, PageContent,
    TableRowFragment, DIAGNOSTIC_CATALOGUE, DIAGNOSTIC_CODES, IMAGE_MIN_DPI,
};
pub use model::{Block, BlockKind, Document, Theme, SCHEMA_ID};
pub use validate::{validate_value, ValidationError};

/// Schéma JSON publié, source unique (schema/pagette-0.1.schema.json).
pub const SCHEMA_JSON: &str = include_str!("../../../schema/pagette-0.1.schema.json");

/// Alias historique M1 ; le catalogue complet M2 est DIAGNOSTIC_CODES.
pub const DIAGNOSTIC_CODES_M1: [&str; 5] = [
    "TABLE_OVERFLOW_X",
    "IMAGE_TOO_LARGE",
    "HEADING_ORPHAN",
    "LINK_BROKEN",
    "BLOCK_NOT_MEASURED",
];

pub const PATCH_OPERATIONS: [&str; 23] = [
    "insert_block",
    "update_block",
    "delete_block",
    "move_block",
    "set_theme",
    "set_page",
    "set_section_header",
    "set_section_footer",
    "set_table_column_width",
    "add_table_row",
    "replace_text",
    "set_paragraph_format",
    "set_run_format",
    "set_list_format",
    "set_table_format",
    "set_cell_format",
    "set_list_item_checked",
    "set_caption",
    "set_note",
    "set_cross_ref",
    "set_variables",
    "set_values",
    "set_field",
];

/// Parse un document déjà validé.
pub fn parse_document(value: &serde_json::Value) -> Result<Document, String> {
    serde_json::from_value(value.clone()).map_err(|e| format!("modèle illisible : {e}"))
}
