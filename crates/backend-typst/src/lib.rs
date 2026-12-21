//! Backend Typst de pagette (plan §3) : génération du source avec plages
//! d'octets par bloc, `World` confiné, géométrie depuis les frames
//! (mécanisme Span prouvé par le spike S0), export PDF et aperçus PNG.
//! Toute l'API Typst instable est isolée dans cette crate.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use pagette_core::audit::{
    BBox, ClippedItem, FontMeasure, Fragment, GlyphMissing, ImageMeasure, Layout, LineFragment,
    NoteFragment, PageContent, RunFontMissing, TableRowFragment,
};
use pagette_core::model::{
    caption_fields, cell_presentation, numbering_parts, numbering_typst_symbol, roman_lower,
    table_cell_positions, Block, BlockKind, Cell, Document, ListItem, ListKind, Note,
    ResolvedBorder, ResolvedCaption, ResolvedList, Run, TabStop, Theme,
};
use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::layout::{Abs, Frame, FrameItem, Point, Transform};
use typst::syntax::{FileId, RootedPath, Source, Span, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::visualize::Geometry;
use typst::{Library, LibraryExt, World, WorldExt};
use typst_layout::PagedDocument;

pub const TYPST_VERSION: &str = "0.15.1";
const MAX_ASSET_BYTES: u64 = 32 * 1024 * 1024;

pub struct Compiled {
    pub layout: Layout,
    pub warnings: Vec<String>,
    pub source: String,
    document: PagedDocument,
}

impl Compiled {
    pub fn pdf(&self) -> Result<Vec<u8>, String> {
        typst_pdf::pdf(&self.document, &typst_pdf::PdfOptions::default())
            .map_err(|errors| join_diagnostics(&errors))
    }

    /// Aperçus PNG, une image par page demandée (1-indexées).
    pub fn png_pages(&self, pages: &[usize], dpi: f64) -> Result<Vec<(usize, Vec<u8>)>, String> {
        let mut out = Vec::new();
        for &page in pages {
            let Some(page_obj) = self.document.pages().get(page - 1) else {
                return Err(format!(
                    "page {page} hors limites ({} pages).",
                    self.document.pages().len()
                ));
            };
            let opts = typst_render::RenderOptions {
                pixel_per_pt: typst::utils::Scalar::new(dpi / 72.0),
                render_bleed: false,
            };
            let pixmap = typst_render::render(page_obj, &opts);
            let png = pixmap
                .encode_png()
                .map_err(|e| format!("encodage PNG : {e}"))?;
            out.push((page, png));
        }
        Ok(out)
    }
}

fn join_diagnostics(errors: &[typst::diag::SourceDiagnostic]) -> String {
    errors
        .iter()
        .map(|e| e.message.to_string())
        .collect::<Vec<_>>()
        .join(" ; ")
}

/// Compile le document : génération, mise en page, géométrie mesurée.
/// `root` borne la lecture des assets (images) à l'espace de travail.
pub fn compile(doc: &Document, root: &Path) -> Result<Compiled, String> {
    // Champs et variables (M4.8) : le rendu porte sur le document
    // résolu (placeholders substitués, conditions appliquées), comme
    // l'audit et le DOCX. Idempotent sur un document déjà résolu.
    let resolved = pagette_core::fields::resolve_document(
        doc,
        &pagette_core::fields::ResolveOptions::default(),
    )
    .document;
    let doc = &resolved;
    let assets = load_assets(doc, root)?;
    let (source, ranges) = generate(doc);
    let world = PagetteWorld::new(source.clone(), assets.clone());
    let warned = typst::compile::<PagedDocument>(&world);
    let warnings: Vec<String> = warned
        .warnings
        .iter()
        .map(|w| w.message.to_string())
        .collect();
    let document = warned.output.map_err(|errors| join_diagnostics(&errors))?;
    let layout = measure(&world, &document, &ranges, doc, &assets);
    Ok(Compiled {
        layout,
        warnings,
        source,
        document,
    })
}

/// Familles de polices embarquées disponibles.
pub fn embedded_font_families() -> Vec<String> {
    let mut families: Vec<String> = Vec::new();
    for data in typst_assets::fonts() {
        let bytes = Bytes::new(data.to_vec());
        let mut index = 0;
        while let Some(font) = Font::new(bytes.clone(), index) {
            let family = font.info().family.clone();
            if !families.contains(&family) {
                families.push(family);
            }
            index += 1;
        }
    }
    families.sort();
    families
}

// ---------------------------------------------------------------- assets

fn load_assets(doc: &Document, root: &Path) -> Result<HashMap<String, Bytes>, String> {
    let root = root
        .canonicalize()
        .map_err(|e| format!("espace de travail illisible {} : {e}", root.display()))?;
    let mut assets = HashMap::new();
    for block in doc.iter_blocks() {
        if let BlockKind::Image { src, .. } = &block.kind {
            let virtual_path = asset_virtual_path(block);
            if assets.contains_key(&virtual_path) {
                continue;
            }
            let candidate = root.join(src);
            let canonical = candidate
                .canonicalize()
                .map_err(|_| format!("image introuvable : {src}"))?;
            if !canonical.starts_with(&root) {
                return Err(format!("image hors espace de travail : {src}"));
            }
            let meta = std::fs::metadata(&canonical)
                .map_err(|e| format!("image illisible {src} : {e}"))?;
            if meta.len() > MAX_ASSET_BYTES {
                return Err(format!(
                    "image trop lourde : {src} ({} octets, maximum {MAX_ASSET_BYTES}).",
                    meta.len()
                ));
            }
            let bytes =
                std::fs::read(&canonical).map_err(|e| format!("image illisible {src} : {e}"))?;
            assets.insert(virtual_path, Bytes::new(bytes));
        }
    }
    Ok(assets)
}

fn asset_virtual_path(block: &Block) -> String {
    let ext = match &block.kind {
        BlockKind::Image { src, .. } => Path::new(src)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase(),
        _ => "png".into(),
    };
    format!("assets/{}.{}", block.id.replace('.', "-"), ext)
}

// ---------------------------------------------------------------- World

struct PagetteWorld {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    main: FileId,
    source: Source,
    files: HashMap<String, Bytes>,
}

impl PagetteWorld {
    fn new(text: String, files: HashMap<String, Bytes>) -> Self {
        let mut fonts = Vec::new();
        let mut book = FontBook::new();
        for data in typst_assets::fonts() {
            let bytes = Bytes::new(data.to_vec());
            let mut index = 0;
            while let Some(font) = Font::new(bytes.clone(), index) {
                book.push(font.info().clone());
                fonts.push(font);
                index += 1;
            }
        }
        let main = FileId::new(RootedPath::new(
            VirtualRoot::Project,
            VirtualPath::new("main.typ").unwrap(),
        ));
        let source = Source::new(main, text);
        Self {
            library: LazyHash::new(Library::default()),
            book: LazyHash::new(book),
            fonts,
            main,
            source,
            files,
        }
    }
}

impl World for PagetteWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }
    fn main(&self) -> FileId {
        self.main
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main {
            Ok(self.source.clone())
        } else {
            Err(FileError::NotFound(
                id.get().vpath().get_without_slash().into(),
            ))
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let path = id.get().vpath().get_without_slash();
        if let Some(bytes) = self.files.get(path) {
            Ok(bytes.clone())
        } else if id == self.main {
            Ok(Bytes::from_string(self.source.text().to_string()))
        } else {
            Err(FileError::NotFound(path.into()))
        }
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index).cloned()
    }
    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        // Date fixe : rendu reproductible, pas de dépendance à l'horloge.
        Datetime::from_ymd(2026, 1, 1)
    }
}

// ---------------------------------------------------------------- génération

/// Plage source attribuable : bloc entier ou ligne de tableau.
#[derive(Clone, Debug)]
pub struct RangeInfo {
    pub id: String,
    pub range: Range<usize>,
    /// (index de ligne, en-tête) pour une ligne de tableau.
    pub row: Option<(i64, bool)>,
}

struct Gen {
    src: String,
    ranges: Vec<RangeInfo>,
    theme: Theme,
    /// Identifiants existants : un lien interne cassé est rendu en texte
    /// simple (sinon Typst refuse de compiler) et signalé par l'audit.
    ids: HashSet<String>,
    /// Listes résolues (M4.6) : formats, départ effectif, reprise.
    lists: std::collections::HashMap<String, ResolvedList>,
    /// Légendes numérotées résolues (M4.7).
    captions: HashMap<String, ResolvedCaption>,
    /// Texte visable par un renvoi `text` (M4.7) : titre ou légende.
    ref_texts: HashMap<String, String>,
    /// Entrées des tables des figures/tableaux (M4.7).
    caption_entries: HashMap<&'static str, Vec<(String, ResolvedCaption)>>,
    /// Notes de fin dans l'ordre de numérotation (M4.7).
    endnotes: Vec<Note>,
    /// Marqueurs de notes de fin déjà émis (M4.7).
    endnote_counter: usize,
    /// Blocs devant porter une étiquette Typst (M4.7) : cibles de lien
    /// interne ou de renvoi, légendes numérotées (page des tables).
    labeled: HashSet<String>,
    /// Contexte de cellule courant (M4.6) pour les blocs imbriqués :
    /// alignement par défaut et présentation de ligne de titre.
    cell_ctx: Option<CellCtx>,
    /// Langue du document (M4.8) : locale par défaut des champs.
    lang: String,
}

#[derive(Clone)]
struct CellCtx {
    align: Option<String>,
    text_color: Option<String>,
    bold: bool,
}

pub fn generate(doc: &Document) -> (String, Vec<RangeInfo>) {
    // Résolution M4.8 idempotente (voir compile).
    let resolved = pagette_core::fields::resolve_document(
        doc,
        &pagette_core::fields::ResolveOptions::default(),
    )
    .document;
    let doc = &resolved;
    let theme = doc.theme.resolve();
    let margins = doc.page.margins_mm;
    let paper = match doc.page.size.as_str() {
        "A5" => "a5",
        "Letter" => "us-letter",
        _ => "a4",
    };
    // Étiquettes Typst (M4.7) : tout bloc visé par un lien interne ou
    // un renvoi, plus les légendes numérotées (page dans les tables).
    // Avant M4.7 seuls les titres portaient une étiquette : un lien
    // vers un paragraphe faisait échouer la compilation.
    let ids: HashSet<String> = doc.iter_blocks().iter().map(|b| b.id.clone()).collect();
    let mut labeled: HashSet<String> = doc.resolved_captions().keys().cloned().collect();
    for (_, run) in doc.runs_in_render_order() {
        if let Some(target) = run.link.as_deref().and_then(|l| l.strip_prefix('#')) {
            if ids.contains(target) {
                labeled.insert(target.to_string());
            }
        }
        if let Some(cross_ref) = &run.cross_ref {
            if ids.contains(&cross_ref.target) {
                labeled.insert(cross_ref.target.clone());
            }
        }
    }
    let ref_texts: HashMap<String, String> = doc
        .iter_blocks()
        .into_iter()
        .filter_map(|block| match &block.kind {
            BlockKind::Heading { .. } => Some((block.id.clone(), block.plain_text())),
            BlockKind::Image { .. } | BlockKind::Table { .. } => caption_fields(block)
                .and_then(|(caption, ..)| caption)
                .map(|caption| (block.id.clone(), caption.to_string())),
            _ => None,
        })
        .collect();
    let mut gen = Gen {
        src: String::new(),
        ranges: Vec::new(),
        theme: theme.clone(),
        ids,
        lists: doc.resolved_lists(),
        captions: doc.resolved_captions(),
        ref_texts,
        caption_entries: HashMap::from([
            ("figures", doc.caption_entries("figures")),
            ("tables", doc.caption_entries("tables")),
        ]),
        endnotes: doc.endnotes().into_iter().map(|(_, note)| note).collect(),
        endnote_counter: 0,
        labeled,
        cell_ctx: None,
        lang: doc.metadata.lang.clone(),
    };
    gen.src.push_str(&format!(
        "#set document(title: {}, author: {})\n",
        typst_string(&doc.metadata.title),
        typst_string(doc.metadata.author.as_deref().unwrap_or(""))
    ));
    gen.src.push_str(&format!(
        "#set page(paper: \"{paper}\", flipped: {}, margin: (top: {}mm, right: {}mm, bottom: {}mm, left: {}mm))\n",
        doc.page.landscape,
        num(margins.top),
        num(margins.right),
        num(margins.bottom),
        num(margins.left)
    ));
    gen.src.push_str(&format!(
        "#set text(font: {}, size: {}pt, lang: {}, hyphenate: true, fill: rgb(\"{}\"))\n",
        typst_string(&theme.font),
        num(theme.body_pt),
        typst_string(&doc.metadata.lang),
        theme.text
    ));
    gen.src
        .push_str("#set par(justify: true, leading: 0.72em, spacing: 1.1em)\n");
    for (level, size) in [
        (1, theme.h1_pt),
        (2, theme.h2_pt),
        (3, theme.h3_pt),
        (4, theme.h4_pt),
    ] {
        let fill = if level <= 2 {
            format!(", fill: rgb(\"{}\")", theme.accent)
        } else {
            String::new()
        };
        gen.src.push_str(&format!(
            "#show heading.where(level: {level}): set text(size: {}pt{fill})\n",
            num(size)
        ));
    }
    gen.src.push_str("#set heading(numbering: none)\n\n");

    for section in &doc.sections {
        if let Some(header) = &section.header {
            let align = header.align.as_deref().unwrap_or("right");
            gen.src.push_str(&format!(
                "#set page(header: align({align})[#text(size: 8.5pt, fill: rgb(\"{}\"))[{}]])\n",
                theme.muted,
                header_footer_text(&header.text)
            ));
        }
        if let Some(footer) = &section.footer {
            let align = footer.align.as_deref().unwrap_or("center");
            gen.src.push_str(&format!(
                "#set page(footer: align({align})[#text(size: 8.5pt, fill: rgb(\"{}\"))[{}]])\n",
                theme.muted,
                header_footer_text(&footer.text)
            ));
        }
        if let Some(columns) = section.columns {
            gen.src
                .push_str(&format!("#set page(columns: {columns})\n"));
        }
        for block in &section.blocks {
            gen.emit_block(block);
            gen.src.push_str("\n\n");
        }
        if section.columns.is_some() {
            gen.src.push_str("#set page(columns: 1)\n");
        }
    }
    // Notes de fin sans bloc `endnotes` (M4.7) : ajoutées en fin de
    // document, attribuées à une plage synthétique pour la géométrie.
    let has_endnotes_block = doc
        .iter_blocks()
        .iter()
        .any(|b| matches!(b.kind, BlockKind::Endnotes { .. }));
    if !gen.endnotes.is_empty() && !has_endnotes_block {
        let code = gen.endnotes_code(None);
        let start = gen.src.len();
        gen.src.push_str(&code);
        gen.ranges.push(RangeInfo {
            id: "pagette:endnotes".into(),
            range: start..gen.src.len(),
            row: None,
        });
    }
    (gen.src, gen.ranges)
}

fn header_footer_text(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let next = ["{page}", "{pages}"]
            .iter()
            .filter_map(|p| rest.find(p).map(|i| (i, *p)))
            .min_by_key(|(i, _)| *i);
        match next {
            None => {
                out.push_str(&esc(rest));
                break;
            }
            Some((i, placeholder)) => {
                out.push_str(&esc(&rest[..i]));
                out.push_str(if placeholder == "{pages}" {
                    "#context counter(page).final().first()"
                } else {
                    "#context counter(page).get().first()"
                });
                rest = &rest[i + placeholder.len()..];
            }
        }
    }
    out
}

impl Gen {
    /// Étiquette Typst d'un bloc visé (M4.7), ou chaîne vide.
    fn label_suffix(&self, block: &Block) -> String {
        if self.labeled.contains(&block.id) {
            format!(" <pagette-{}>", block.id.replace('.', "-"))
        } else {
            String::new()
        }
    }

    /// Paragraphe de légende (M4.7) : étiquette numérotée en gras,
    /// texte en italique atténué, comme le style Caption DOCX.
    fn caption_code(
        &self,
        caption: Option<&ResolvedCaption>,
        plain: Option<&str>,
        align: &str,
    ) -> String {
        let content = match caption {
            Some(caption) => match caption.caption.as_deref().filter(|c| !c.trim().is_empty()) {
                Some(text) => format!("*{}* — {}", esc(&caption.label_text()), esc(text)),
                None => format!("*{}*", esc(&caption.label_text())),
            },
            None => esc(plain.unwrap_or_default()),
        };
        format!(
            "#align({align})[#text(size: 9pt, fill: rgb(\"{}\"), style: \"italic\")[{content}]]",
            self.theme.muted
        )
    }

    /// Bloc des notes de fin (M4.7) : titre et notes numérotées en
    /// chiffres romains minuscules, comme les marqueurs.
    fn endnotes_code(&mut self, title: Option<&str>) -> String {
        let theme = self.theme.clone();
        let mut parts = vec![format!(
            "#text(size: {}pt, fill: rgb(\"{}\"), weight: \"bold\")[{}]",
            num(theme.h2_pt),
            theme.accent,
            esc(title.unwrap_or("Notes de fin"))
        )];
        if self.endnotes.is_empty() {
            parts.push(format!(
                "#text(fill: rgb(\"{}\"), style: \"italic\")[Aucune note de fin.]",
                theme.muted
            ));
        }
        let notes = self.endnotes.clone();
        for (index, note) in notes.iter().enumerate() {
            let content = self.runs_code(&note.runs(), false);
            parts.push(format!(
                "#block[#super[{}] {content}]",
                roman_lower(index as u32 + 1)
            ));
        }
        parts.join("\n\n")
    }

    /// Présentation de ligne de titre héritée par un bloc de cellule
    /// (M4.6) : gras et couleur forcés, les couleurs de run priment.
    fn force_wrap(&self, content: String) -> String {
        let Some(ctx) = &self.cell_ctx else {
            return content;
        };
        if !ctx.bold && ctx.text_color.is_none() {
            return content;
        }
        let mut args = Vec::new();
        if let Some(color) = &ctx.text_color {
            args.push(format!("fill: rgb(\"{color}\")"));
        }
        if ctx.bold {
            args.push("weight: \"bold\"".to_string());
        }
        format!("#text({})[{content}]", args.join(", "))
    }

    /// Contenu d'une cellule de tableau pro (M4.6) : runs directs avec
    /// présentation, ou blocs imbriqués générés dans un tampon séparé
    /// (plages relatives au contenu, à décaler par l'appelant).
    fn cell_pro_content(
        &mut self,
        cell: &Cell,
        column_align: Option<&str>,
        presentation: &pagette_core::model::CellPresentation,
    ) -> (String, Vec<RangeInfo>) {
        if cell.blocks().is_empty() {
            let content = cell_content(self, cell, column_align);
            let mut args = Vec::new();
            if let Some(color) = &presentation.text_color {
                args.push(format!("fill: rgb(\"{color}\")"));
            }
            if presentation.bold {
                args.push("weight: \"bold\"".to_string());
            }
            let content = if args.is_empty() {
                content
            } else {
                format!("#text({})[{content}]", args.join(", "))
            };
            return (content, Vec::new());
        }
        let saved_src = std::mem::take(&mut self.src);
        let saved_ranges = std::mem::take(&mut self.ranges);
        let saved_ctx = self.cell_ctx.take();
        self.cell_ctx = Some(CellCtx {
            align: cell.align().or(column_align).map(str::to_string),
            text_color: presentation.text_color.clone(),
            bold: presentation.bold,
        });
        for (index, inner) in cell.blocks().iter().enumerate() {
            if index > 0 {
                self.src.push_str("\n\n");
            }
            self.emit_block(inner);
        }
        let content = std::mem::take(&mut self.src);
        let ranges = std::mem::take(&mut self.ranges);
        self.src = saved_src;
        self.ranges = saved_ranges;
        self.cell_ctx = saved_ctx;
        (content, ranges)
    }

    fn emit_block(&mut self, block: &Block) {
        let start = self.src.len();
        // Étiquette d'un bloc visé sans élément étiquetable propre
        // (M4.7) : métadonnée maintenue avec le bloc suivant. Titres,
        // images et tableaux portent l'étiquette sur leur élément.
        if self.labeled.contains(&block.id)
            && !matches!(
                block.kind,
                BlockKind::Heading { .. } | BlockKind::Image { .. } | BlockKind::Table { .. }
            )
        {
            self.src.push_str(&format!(
                "#block(sticky: true)[#metadata(none) <pagette-{}>]\n\n",
                block.id.replace('.', "-")
            ));
        }
        self.block_code(block);
        let end = self.src.len();
        self.ranges.push(RangeInfo {
            id: block.id.clone(),
            range: start..end,
            row: None,
        });
    }

    fn block_code(&mut self, block: &Block) {
        let theme = self.theme.clone();
        match &block.kind {
            BlockKind::Heading {
                level,
                text,
                runs,
                keep_with_next,
                allow_breaks,
            } => {
                let content = if runs.is_empty() {
                    breakable_esc(text, *allow_breaks == Some(true))
                } else {
                    self.runs_code(runs, *allow_breaks == Some(true))
                };
                let heading = format!(
                    "{} {} <pagette-{}>",
                    "=".repeat(*level as usize),
                    content,
                    block.id.replace('.', "-")
                );
                if *keep_with_next == Some(false) {
                    // Désactive le maintien avec le bloc suivant (sticky).
                    self.src
                        .push_str(&format!("#block(sticky: false)[{heading}]"));
                } else {
                    self.src.push_str(&heading);
                }
            }
            BlockKind::Paragraph {
                runs,
                align,
                line_spacing,
                space_before_pt,
                space_after_pt,
                indent_left_mm,
                indent_right_mm,
                first_line_indent_mm,
                hanging_indent_mm,
                tab_stops,
                widow_orphan_control,
                keep_together,
                allow_breaks,
            } => {
                let allow = *allow_breaks == Some(true);
                // Alignement de cellule par défaut (M4.6).
                let align_owned: Option<String> = align
                    .clone()
                    .or_else(|| self.cell_ctx.as_ref().and_then(|c| c.align.clone()));
                let align = &align_owned;
                let indent_left = indent_left_mm.unwrap_or(0.0);
                let first_line = first_line_indent_mm.unwrap_or(0.0);
                // Tabulations : sauts mesurés (context + measure), les
                // positions des taquets sont relatives au bord gauche de
                // la zone de texte, retraits compris dans le cumul initial.
                let mut content = if runs.iter().any(|r| r.text.contains('\t')) {
                    tabbed_paragraph_code(self, runs, tab_stops, indent_left + first_line, allow)
                } else {
                    self.runs_code(runs, allow)
                };
                content = self.force_wrap(content);
                if first_line > 0.0 {
                    // par(first-line-indent) ne s'applique pas dans un
                    // block isolé (vérifié sur Typst 0.15.1, même avec
                    // all: true) : retrait en espace horizontale initiale,
                    // que le repli de ligne et l'audit mesurent.
                    content = format!("#h({}mm){content}", num(first_line));
                }
                if *widow_orphan_control == Some(false) {
                    content =
                        format!("#block[#set text(costs: (widow: 0%, orphan: 0%)); {content}]");
                }
                if *keep_together == Some(true) {
                    content = format!("#block(breakable: false)[{content}]");
                }
                // Typographie fine (M4.5) : sans aucun champ, génération
                // historique inchangée (justifié par défaut global).
                let hanging = hanging_indent_mm.unwrap_or(0.0);
                let has_format = line_spacing.is_some()
                    || space_before_pt.is_some()
                    || space_after_pt.is_some()
                    || indent_left_mm.is_some()
                    || indent_right_mm.is_some()
                    || first_line > 0.0
                    || hanging > 0.0;
                if !has_format {
                    match align.as_deref() {
                        Some(a @ ("center" | "right" | "left")) => {
                            self.src.push_str(&format!("#align({a})[{content}]"))
                        }
                        _ => self.src.push_str(&content),
                    }
                } else {
                    let justify = !matches!(align.as_deref(), Some("left" | "center" | "right"));
                    let mut par_args = vec![format!("justify: {justify}")];
                    if let Some(multiple) = line_spacing {
                        // Multiple façon Word : simple ≈ 1,2 em de ligne
                        // de base ; leading = espace entre lignes.
                        let leading = (multiple * 1.2 - 1.0).max(0.0);
                        par_args.push(format!("leading: {}em", num(leading)));
                    }
                    if hanging > 0.0 {
                        par_args.push(format!("hanging-indent: {}mm", num(hanging)));
                    }
                    // Compensation de boîte de ligne : Typst mesure
                    // above/below entre boîtes de ligne (~0,66 em),
                    // Word entre hauteurs de ligne complètes. Sans
                    // elle, space_after=0 collerait les lignes de base
                    // à 7 pt pour un corps de 11. Mesuré sur le rendu.
                    let leading_em = line_spacing
                        .map(|m| (m * 1.2 - 1.0).max(0.0))
                        .unwrap_or(0.72);
                    let comp_pt = ((leading_em + 1.0 - 0.66) * theme.body_pt).max(0.0);
                    if let Some(after) = space_after_pt {
                        par_args.push(format!("spacing: {}pt", num(after + comp_pt)));
                    }
                    // Retrait suspendu natif Typst (hanging-indent) :
                    // pad = seul retrait gauche du modèle.
                    let pad_left = indent_left;
                    let pad_right = indent_right_mm.unwrap_or(0.0);
                    if pad_left != 0.0 || pad_right != 0.0 {
                        content = format!(
                            "#pad(left: {}mm, right: {}mm)[{content}]",
                            num(pad_left),
                            num(pad_right)
                        );
                    }
                    if let Some(a @ ("center" | "right")) = align.as_deref() {
                        content = format!("#align({a})[{content}]");
                    }
                    // width 100 % : sans lui le block épouse le contenu
                    // et align/retrait de première ligne n'ont pas de
                    // largeur de référence.
                    let mut block_args = vec!["width: 100%".to_string()];
                    if let Some(before) = space_before_pt {
                        block_args.push(format!("above: {}pt", num(before + comp_pt)));
                    }
                    if let Some(after) = space_after_pt {
                        block_args.push(format!("below: {}pt", num(after + comp_pt)));
                    }
                    let args = format!("({})", block_args.join(", "));
                    self.src.push_str(&format!(
                        "#block{args}[#set par({}); {content}]",
                        par_args.join(", ")
                    ));
                }
            }
            BlockKind::List {
                ordered,
                items,
                allow_breaks,
                ..
            } => {
                let allow = *allow_breaks == Some(true);
                let spec = self.lists.get(&block.id).cloned();
                let code = match &spec {
                    Some(spec) if spec.kind == ListKind::Checklist => {
                        checklist_code(self, items, allow, &theme)
                    }
                    Some(spec) if spec.kind == ListKind::Ordered && spec.pro => {
                        enum_code(self, items, spec, 0, allow)
                    }
                    _ => {
                        // Chemin historique : marqueurs markup - / +.
                        let mut lines = Vec::new();
                        list_lines(self, items, *ordered, 0, allow, &mut lines);
                        lines.join("\n")
                    }
                };
                let code = self.force_wrap(code);
                self.src.push_str(&code);
            }
            BlockKind::Table {
                columns,
                header,
                rows,
                repeat_header,
                row_breakable,
                style,
                header_row,
                banded_rows,
                total_row,
                vertical_align,
                borders,
                ..
            } => {
                let widths = columns
                    .iter()
                    .map(|c| c.width.clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                // justify n'est pas un alignement Typst : par(justify)
                // par cellule (cell_content), align left au niveau table.
                let aligns = columns
                    .iter()
                    .map(|c| match c.align.as_deref() {
                        Some(a @ ("center" | "right")) => a.to_string(),
                        _ => "left".into(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let breakable_arg = match row_breakable {
                    Some(true) => ", breakable: true",
                    Some(false) => ", breakable: false",
                    None => "",
                };
                // Tableau « pro » (M4.6) dès qu'un champ de style, de
                // bordure, de fond, d'alignement vertical ou de contenu
                // riche est présent ; sinon génération historique exacte.
                let pro_table = style.is_some()
                    || header_row.is_some()
                    || banded_rows.is_some()
                    || total_row.is_some()
                    || vertical_align.is_some()
                    || borders.is_some()
                    || columns
                        .iter()
                        .any(|c| c.vertical_align.is_some() || c.background.is_some())
                    || header.iter().chain(rows.iter().flatten()).any(|cell| {
                        cell.background().is_some()
                            || cell.borders().is_some()
                            || cell.vertical_align().is_some()
                            || !cell.blocks().is_empty()
                    });
                let positions = table_cell_positions(columns, header, rows);
                let row_count = positions.len();
                // Code construit localement pour enregistrer les plages de
                // chaque ligne (attribution géométrique par ligne) et des
                // blocs imbriqués en cellule.
                let mut code = if pro_table {
                    format!(
                        "#table(columns: ({widths}), align: ({aligns}), inset: 6pt, stroke: none"
                    )
                } else {
                    format!(
                        "#table(columns: ({widths}), align: ({aligns}), inset: 6pt, stroke: 0.7pt + rgb(\"{}\")",
                        theme.accent
                    )
                };
                let mut row_ranges: Vec<(i64, bool, Range<usize>)> = Vec::new();
                let mut inner_ranges: Vec<RangeInfo> = Vec::new();
                for row_positions in &positions {
                    let is_header = row_positions.first().map(|p| p.is_header).unwrap_or(false);
                    let data_row = row_positions.first().and_then(|p| p.data_row);
                    code.push_str(", ");
                    let start = code.len();
                    if is_header {
                        let repeat = if *repeat_header {
                            ""
                        } else {
                            "repeat: false, "
                        };
                        code.push_str(&format!("table.header({repeat}"));
                    }
                    for (cell_index, position) in row_positions.iter().enumerate() {
                        if cell_index > 0 {
                            code.push_str(", ");
                        }
                        let cell = position.cell;
                        let column_align =
                            columns.get(position.col).and_then(|c| c.align.as_deref());
                        if !pro_table {
                            let content = cell_content(self, cell, column_align);
                            if is_header {
                                code.push_str(&format!(
                                    "table.cell(fill: rgb(\"{}\"){})[#text(fill: white, weight: \"bold\")[{}]]",
                                    theme.accent,
                                    cell_span_args(cell),
                                    content
                                ));
                            } else {
                                let args = format!("{}{}", cell_span_args(cell), breakable_arg);
                                if args.is_empty() {
                                    code.push_str(&format!("[{content}]"));
                                } else {
                                    code.push_str(&format!(
                                        "table.cell({})[{content}]",
                                        args.trim_start_matches(", ")
                                    ));
                                }
                            }
                            continue;
                        }
                        // Présentation effective partagée (M4.6) : fond,
                        // bordures par côté, alignement vertical, gras.
                        let presentation =
                            cell_presentation(&theme, block, position, row_count, rows.len());
                        let mut args: Vec<String> = Vec::new();
                        if cell.colspan() > 1 {
                            args.push(format!("colspan: {}", cell.colspan()));
                        }
                        if cell.rowspan() > 1 {
                            args.push(format!("rowspan: {}", cell.rowspan()));
                        }
                        if let Some(fill) = &presentation.fill {
                            args.push(format!("fill: rgb(\"{fill}\")"));
                        }
                        args.push(format!(
                            "stroke: (top: {}, right: {}, bottom: {}, left: {})",
                            stroke_code(&presentation.borders[0]),
                            stroke_code(&presentation.borders[1]),
                            stroke_code(&presentation.borders[2]),
                            stroke_code(&presentation.borders[3])
                        ));
                        let horizontal = cell
                            .align()
                            .or(column_align)
                            .filter(|a| matches!(*a, "left" | "center" | "right"));
                        let vertical = match presentation.vertical_align.as_str() {
                            "center" => Some("horizon"),
                            "bottom" => Some("bottom"),
                            _ => None,
                        };
                        match (horizontal, vertical) {
                            (Some(h), Some(v)) => args.push(format!("align: {h} + {v}")),
                            (Some(h), None) => args.push(format!("align: {h}")),
                            (None, Some(v)) => args.push(format!("align: {v}")),
                            (None, None) => {}
                        }
                        if !breakable_arg.is_empty() {
                            args.push(breakable_arg.trim_start_matches(", ").to_string());
                        }
                        code.push_str(&format!("table.cell({})[", args.join(", ")));
                        let content_offset = code.len();
                        let (content, ranges) =
                            self.cell_pro_content(cell, column_align, &presentation);
                        for range in ranges {
                            inner_ranges.push(RangeInfo {
                                id: range.id,
                                range: content_offset + range.range.start
                                    ..content_offset + range.range.end,
                                row: range.row,
                            });
                        }
                        code.push_str(&content);
                        code.push(']');
                    }
                    if is_header {
                        code.push(')');
                    }
                    row_ranges.push((
                        data_row.map(|i| i as i64).unwrap_or(-1),
                        is_header,
                        start..code.len(),
                    ));
                }
                code.push(')');
                // Légende de tableau (M4.7) : numérotée au-dessus par
                // défaut (maintenue avec le tableau), libre sinon.
                // L'étiquette Typst va sur l'élément table.
                let resolved = self.captions.get(&block.id).cloned();
                let (caption_plain, caption_numbered) = match caption_fields(block) {
                    Some((caption, numbered, ..)) => (caption.map(str::to_string), numbered),
                    None => (None, None),
                };
                let caption_para = if resolved.is_some() {
                    Some(self.caption_code(resolved.as_ref(), None, "left"))
                } else if caption_numbered == Some(false) {
                    caption_plain
                        .as_deref()
                        .map(|caption| self.caption_code(None, Some(caption), "left"))
                } else {
                    caption_plain
                        .as_deref()
                        .map(|caption| self.caption_code(None, Some(caption), "left"))
                };
                let position = resolved
                    .as_ref()
                    .map(|c| c.position.as_str())
                    .unwrap_or("above");
                let label = self.label_suffix(block);
                let (prefix, suffix) = match (&caption_para, position) {
                    (Some(caption), "below") => (String::new(), format!("{label}\n\n{caption}")),
                    (Some(caption), _) => (
                        format!("#block(sticky: true)[{caption}]\n\n"),
                        label.clone(),
                    ),
                    (None, _) => (String::new(), label.clone()),
                };
                let offset = prefix.len();
                let base = self.src.len();
                for (row, is_header, range) in row_ranges {
                    self.ranges.push(RangeInfo {
                        id: block.id.clone(),
                        range: base + offset + range.start..base + offset + range.end,
                        row: Some((row, is_header)),
                    });
                }
                for range in inner_ranges {
                    self.ranges.push(RangeInfo {
                        id: range.id,
                        range: base + offset + range.range.start..base + offset + range.range.end,
                        row: range.row,
                    });
                }
                self.src.push_str(&prefix);
                self.src.push_str(&code);
                self.src.push_str(&suffix);
            }
            BlockKind::Image {
                alt,
                caption,
                caption_numbered,
                width_mm,
                height_mm,
                ..
            } => {
                let mut args = vec![typst_string(&asset_virtual_path(block))];
                if let Some(w) = width_mm {
                    args.push(format!("width: {}mm", num(*w)));
                }
                if let Some(h) = height_mm {
                    args.push(format!("height: {}mm", num(*h)));
                }
                args.push(format!("alt: {}", typst_string(alt)));
                let image = format!("image({})", args.join(", "));
                let label = self.label_suffix(block);
                let resolved = self.captions.get(&block.id).cloned();
                if resolved.is_some() || *caption_numbered == Some(false) {
                    // Légende M4.7 : numérotée « Figure 1 — … » ou libre
                    // sans préfixe, image et légende gardées ensemble.
                    let caption_para =
                        self.caption_code(resolved.as_ref(), caption.as_deref(), "center");
                    let position = resolved
                        .as_ref()
                        .map(|c| c.position.as_str())
                        .unwrap_or("below");
                    let inner = if position == "above" {
                        format!("{caption_para}\n\n#align(center)[#{image}]")
                    } else {
                        format!("#align(center)[#{image}]\n\n{caption_para}")
                    };
                    self.src.push_str(&format!(
                        "#block(breakable: false, width: 100%)[{inner}]{label}"
                    ));
                } else {
                    // Chemin historique : figure Typst (préfixe « Fig. n »
                    // du moteur) ou image seule.
                    match caption {
                        Some(caption) => self.src.push_str(&format!(
                            "#figure({image}, caption: [{}]){label}",
                            esc(caption)
                        )),
                        None => self.src.push_str(&format!("#{image}{label}")),
                    }
                }
            }
            BlockKind::Callout {
                kind,
                text,
                runs,
                allow_breaks,
            } => {
                let content = if runs.is_empty() {
                    breakable_esc(text, *allow_breaks == Some(true))
                } else {
                    self.runs_code(runs, *allow_breaks == Some(true))
                };
                let (fill, stroke, style) = match kind.as_str() {
                    "warning" => ("#fdf3e3".to_string(), "#b26a00".to_string(), ""),
                    "quote" => (theme.surface.clone(), theme.muted.clone(), "_"),
                    _ => (theme.surface.clone(), theme.accent.clone(), ""),
                };
                self.src.push_str(&format!(
                    "#block(fill: rgb(\"{fill}\"), stroke: (left: 2.5pt + rgb(\"{stroke}\")), inset: 10pt, radius: 3pt, width: 100%)[{style}{content}{style}]"
                ));
            }
            BlockKind::Columns {
                count,
                gutter_mm,
                blocks,
            } => {
                let gutter = gutter_mm.unwrap_or(8.0);
                self.src
                    .push_str(&format!("#columns({count}, gutter: {}mm)[\n", num(gutter)));
                for inner in blocks {
                    self.emit_block(inner);
                    self.src.push_str("\n\n");
                }
                self.src.push(']');
            }
            BlockKind::Toc { title, depth, .. } => {
                self.src.push_str(&format!(
                    "#outline(title: [{}], depth: {})",
                    esc(title.as_deref().unwrap_or("Sommaire")),
                    depth.unwrap_or(2)
                ));
            }
            BlockKind::CaptionList { kind, title, .. } => {
                // Table des figures/tableaux (M4.7) : entrées générées
                // depuis les légendes numérotées, page résolue par
                // Typst sur l'étiquette de chaque bloc, points de
                // conduite comme le sommaire.
                let list_kind = kind.as_deref().unwrap_or("figures");
                let default_title = if list_kind == "tables" {
                    "Table des tableaux"
                } else {
                    "Table des figures"
                };
                let mut parts = vec![format!(
                    "#text(size: {}pt, fill: rgb(\"{}\"), weight: \"bold\")[{}]",
                    num(theme.h2_pt),
                    theme.accent,
                    esc(title.as_deref().unwrap_or(default_title))
                )];
                let entries = self
                    .caption_entries
                    .get(list_kind)
                    .cloned()
                    .unwrap_or_default();
                if entries.is_empty() {
                    parts.push(format!(
                        "#text(fill: rgb(\"{}\"), style: \"italic\")[{}]",
                        theme.muted,
                        if list_kind == "tables" {
                            "Aucun tableau numéroté."
                        } else {
                            "Aucune figure numérotée."
                        }
                    ));
                }
                for (id, caption) in &entries {
                    let label = format!("<pagette-{}>", id.replace('.', "-"));
                    parts.push(format!(
                        "#block[#link({label})[{}] #box(width: 1fr, repeat(gap: 0.6mm)[.]) #context counter(page).at({label}).first()]",
                        esc(&caption.full_text())
                    ));
                }
                self.src.push_str(&parts.join("\n\n"));
            }
            BlockKind::Endnotes { title } => {
                let code = self.endnotes_code(title.as_deref());
                self.src.push_str(&code);
            }
            BlockKind::PageBreak => self.src.push_str("#pagebreak()"),
            BlockKind::ColumnBreak => self.src.push_str("#colbreak()"),
        }
    }
}

/// Bordure résolue en code Typst (M4.6).
fn stroke_code(border: &ResolvedBorder) -> String {
    match border.style.as_str() {
        "none" => "none".to_string(),
        "dashed" | "dotted" => format!(
            "(paint: rgb(\"{}\"), thickness: {}pt, dash: \"{}\")",
            border.color,
            num(border.width_pt),
            border.style
        ),
        _ => format!("{}pt + rgb(\"{}\")", num(border.width_pt), border.color),
    }
}

/// Contenu de cellule ; alignement justify (colonne ou cellule) en
/// par(justify: true) local, les autres alignements passent par
/// l'argument align de la table/cellule.
fn cell_content(gen: &mut Gen, cell: &Cell, column_align: Option<&str>) -> String {
    let content = gen.runs_code(&cell.runs(), false);
    if cell.align() == Some("justify")
        || (cell.align().is_none() && column_align == Some("justify"))
    {
        format!("#block[#set par(justify: true); {content}]")
    } else {
        content
    }
}

fn cell_span_args(cell: &Cell) -> String {
    let mut args = String::new();
    if cell.colspan() > 1 {
        args.push_str(&format!(", colspan: {}", cell.colspan()));
    }
    if cell.rowspan() > 1 {
        args.push_str(&format!(", rowspan: {}", cell.rowspan()));
    }
    if let Some(align @ ("center" | "right" | "left")) = cell.align() {
        args.push_str(&format!(", align: {align}"));
    }
    args
}

fn list_lines(
    gen: &mut Gen,
    items: &[ListItem],
    ordered: bool,
    depth: usize,
    allow_breaks: bool,
    out: &mut Vec<String>,
) {
    let marker = if ordered { "+" } else { "-" };
    for item in items {
        out.push(format!(
            "{}{} {}",
            "  ".repeat(depth),
            marker,
            gen.runs_code(&item.runs(), allow_breaks)
        ));
        list_lines(gen, item.children(), ordered, depth + 1, allow_breaks, out);
    }
}

/// Liste numérotée pro (M4.6) en fonction `enum` Typst : motif de
/// numérotation par niveau (« 1.a)i. »), départ effectif (reprise
/// comprise) et numérotation complète multi-niveaux (`full`).
fn enum_code(
    gen: &mut Gen,
    items: &[ListItem],
    spec: &ResolvedList,
    depth: usize,
    allow_breaks: bool,
) -> String {
    // Motif Typst par profondeur : un motif est
    // symbole (séparateur symbole)* suffixe. En multi-niveaux complet,
    // les séparateurs sont les suffixes des niveaux parents et le
    // suffixe final celui du niveau courant (« 1.a) », « 1.a)i. ») ;
    // sinon le motif du seul niveau courant (« a) »).
    let level_format = |depth: usize| -> &str {
        spec.levels
            .get(depth.min(2))
            .map(String::as_str)
            .unwrap_or("decimal")
    };
    let pattern: String = if spec.multilevel {
        let mut pattern = String::new();
        for i in 0..=depth {
            if i > 0 {
                pattern.push_str(numbering_parts(level_format(i - 1)).1);
            }
            pattern.push_str(numbering_typst_symbol(level_format(i)));
        }
        pattern.push_str(numbering_parts(level_format(depth)).1);
        pattern
    } else {
        format!(
            "{}{}",
            numbering_typst_symbol(level_format(depth)),
            numbering_parts(level_format(depth)).1
        )
    };
    let mut args = vec![
        format!("numbering: {}", typst_string(&pattern)),
        format!("full: {}", spec.multilevel),
    ];
    if depth == 0 && spec.start != 1 {
        args.push(format!("start: {}", spec.start));
    }
    let mut parts = Vec::new();
    for item in items {
        let mut content = gen.runs_code(&item.runs(), allow_breaks);
        if !item.children().is_empty() {
            content.push_str("\n\n");
            content.push_str(&enum_code(
                gen,
                item.children(),
                spec,
                depth + 1,
                allow_breaks,
            ));
        }
        parts.push(format!("[{content}]"));
    }
    format!("#enum({}, {})", args.join(", "), parts.join(", "))
}

/// Liste à cocher (M4.6) : segments de `list` par état coché/décoché
/// consécutif, marqueur ☐/☑ coloré du thème. L'espacement de
/// paragraphe du bloc englobant est ramené à l'interligne pour que les
/// segments se suivent comme une seule liste.
fn checklist_code(gen: &mut Gen, items: &[ListItem], allow_breaks: bool, theme: &Theme) -> String {
    let mut segments: Vec<String> = Vec::new();
    let mut index = 0;
    while index < items.len() {
        let checked = items[index].checked();
        let mut parts = Vec::new();
        while index < items.len() && items[index].checked() == checked {
            let item = &items[index];
            let mut content = gen.runs_code(&item.runs(), allow_breaks);
            if !item.children().is_empty() {
                content.push_str("\n\n");
                content.push_str(&checklist_code(gen, item.children(), allow_breaks, theme));
            }
            parts.push(format!("[{content}]"));
            index += 1;
        }
        let (marker, color) = if checked {
            ("\u{2611}", &theme.accent)
        } else {
            ("\u{2610}", &theme.muted)
        };
        segments.push(format!(
            "#list(marker: [#text(fill: rgb(\"{color}\"))[{marker}]], tight: true, {})",
            parts.join(", ")
        ));
    }
    format!(
        "#block[#set par(spacing: 0.72em); {}]",
        segments.join("\n\n")
    )
}

/// Texte échappé, avec opportunités de coupure (ZWSP) dans les très longs
/// mots quand `allow_breaks` est actif : correction de TEXT_OVERFLOW.
fn breakable_esc(text: &str, allow_breaks: bool) -> String {
    if !allow_breaks {
        return esc(text);
    }
    let mut out = String::new();
    for token in text.split_inclusive(char::is_whitespace) {
        let trimmed = token.trim_end();
        let suffix = &token[trimmed.len()..];
        if trimmed.chars().count() > 16 {
            for (i, ch) in trimmed.chars().enumerate() {
                if i > 0 && i % 8 == 0 {
                    out.push('\u{200b}');
                }
                out.push_str(&esc(&ch.to_string()));
            }
        } else {
            out.push_str(&esc(trimmed));
        }
        out.push_str(&esc(suffix));
    }
    out
}

fn is_hex_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
}

impl Gen {
    /// Code Typst d'une suite de runs (formatage, liens, notes et
    /// renvois M4.7). Méthode car les marqueurs de notes de fin se
    /// numérotent dans l'ordre d'émission.
    /// Texte généré d'un renvoi croisé (M4.7).
    fn cross_ref_code(&self, cross_ref: &pagette_core::model::CrossRef) -> String {
        let target = cross_ref.target.as_str();
        let label = format!("<pagette-{}>", target.replace('.', "-"));
        let page_code = format!("#context counter(page).at({label}).first()");
        let caption = self.captions.get(target);
        match cross_ref.kind() {
            "page" => {
                if self.ids.contains(target) {
                    page_code
                } else {
                    "?".into()
                }
            }
            "text" => match self.ref_texts.get(target) {
                Some(text) if !text.trim().is_empty() => esc(text),
                _ => "?".into(),
            },
            "label_page" => match caption {
                Some(caption) => format!("{}, page {page_code}", esc(&caption.label_text())),
                None => "?".into(),
            },
            _ => match caption {
                Some(caption) => esc(&caption.label_text()),
                None => "?".into(),
            },
        }
    }

    fn field_code(&self, field: &pagette_core::model::Field, allow_breaks: bool) -> String {
        use pagette_core::fields::{
            format_date, format_datetime, format_time, parse_datetime, resolve_locale,
        };
        let locale = resolve_locale(field.locale.as_deref(), &self.lang);
        match field.kind.as_str() {
            "page" => "#context counter(page).get().first()".into(),
            "pages" => "#context counter(page).final().first()".into(),
            "date" | "time" | "datetime" => match field.value.as_deref().and_then(parse_datetime) {
                Some(dt) => {
                    let text = match field.kind.as_str() {
                        "date" => {
                            format_date(&dt, field.format.as_deref().unwrap_or("medium"), &locale)
                        }
                        "time" => {
                            format_time(&dt, field.format.as_deref().unwrap_or("short"), &locale)
                        }
                        _ => format_datetime(
                            &dt,
                            field.format.as_deref().unwrap_or("medium"),
                            &locale,
                        ),
                    };
                    breakable_esc(&text, allow_breaks)
                }
                None => "?".into(),
            },
            _ => breakable_esc(field.value.as_deref().unwrap_or("?"), allow_breaks),
        }
    }

    fn runs_code(&mut self, runs: &[Run], allow_breaks: bool) -> String {
        let mut out = String::new();
        for run in runs {
            // Formatage direct (M4.5) présent : le code passe en texte mono
            // échappé (le raw Typst ignore fill/size/font du run).
            let direct = run.underline
                || run.strikethrough
                || run.small_caps
                || run.color.is_some()
                || run.highlight.is_some()
                || run.size_pt.is_some()
                || run.font.is_some();
            let mut text = if let Some(field) = &run.field {
                // Champ (M4.8) : page/pages par compteur Typst, le reste
                // par l'instantané résolu, échappé comme tout texte
                // (une valeur hostile ne devient jamais du code).
                self.field_code(field, allow_breaks)
            } else if let Some(cross_ref) = &run.cross_ref {
                // Renvoi croisé (M4.7) : texte généré, page résolue par
                // Typst sur l'étiquette de la cible. Cible cassée : « ? »
                // visible, LINK_BROKEN côté audit.
                self.cross_ref_code(cross_ref)
            } else if run.code && (allow_breaks || direct) {
                // Le raw Typst ne casse pas : texte mono avec ZWSP si demandé.
                let font = run.font.as_deref().unwrap_or("DejaVu Sans Mono");
                let size = match run.size_pt {
                    Some(pt) => format!("{}pt", num(pt)),
                    None => "0.92em".into(),
                };
                format!(
                    "#text(font: {}, size: {size})[{}]",
                    typst_string(font),
                    breakable_esc(&run.text.replace('\t', "    "), allow_breaks)
                )
            } else if run.code {
                format!("`{}`", run.text.replace('`', "'").replace('\t', "    "))
            } else {
                // Hors paragraphe à taquets, \t vaut un saut fixe de 12,7 mm
                // (taquet par défaut Word) ; les paragraphes à tabulations
                // passent par tabbed_paragraph_code.
                breakable_esc(&run.text, allow_breaks).replace('\t', "#h(12.7mm)")
            };
            if run.small_caps {
                text = format!("#smallcaps[{text}]");
            }
            if run.underline {
                text = format!("#underline[{text}]");
            }
            if run.strikethrough {
                text = format!("#strike[{text}]");
            }
            if let Some(highlight) = run.highlight.as_deref().filter(|c| is_hex_color(c)) {
                text = format!("#highlight(fill: rgb(\"{highlight}\"))[{text}]");
            }
            // Couleur / taille / police du run (le code a déjà font+size).
            let mut text_args = Vec::new();
            if let Some(color) = run.color.as_deref().filter(|c| is_hex_color(c)) {
                text_args.push(format!("fill: rgb(\"{color}\")"));
            }
            if !run.code {
                if let Some(pt) = run.size_pt {
                    text_args.push(format!("size: {}pt", num(pt)));
                }
                if let Some(font) = &run.font {
                    text_args.push(format!("font: {}", typst_string(font)));
                }
            }
            if !text_args.is_empty() {
                text = format!("#text({})[{text}]", text_args.join(", "));
            }
            if run.bold {
                text = format!("*{text}*");
            }
            if run.italic {
                text = format!("_{text}_");
            }
            if run.superscript {
                text = format!("#super[{text}]");
            }
            if run.subscript {
                text = format!("#sub[{text}]");
            }
            if run.cross_ref.is_none() && run.field.is_none() {
                if let Some(link) = &run.link {
                    if let Some(target) = link.strip_prefix('#') {
                        if self.ids.contains(target) {
                            text = format!("#link(<pagette-{}>)[{text}]", target.replace('.', "-"));
                        }
                        // Cible absente : texte simple, LINK_BROKEN côté audit.
                    } else {
                        text = format!("#link({})[{text}]", typst_string(link));
                    }
                }
            }
            // Notes (M4.7) : bas de page natif Typst, marqueur de fin en
            // chiffres romains numéroté dans l'ordre d'émission.
            if let Some(note) = &run.footnote {
                let content = self.runs_code(&note.runs(), allow_breaks);
                text.push_str(&format!("#footnote[{content}]"));
            }
            if run.endnote.is_some() {
                self.endnote_counter += 1;
                text.push_str(&format!(
                    "#super[{}]",
                    roman_lower(self.endnote_counter as u32)
                ));
            }
            out.push_str(&text);
        }
        out
    }
}

/// Découpe les runs aux `\t` en segments (format de chaque run conservé).
fn split_tab_segments(runs: &[Run]) -> Vec<Vec<Run>> {
    let mut segments: Vec<Vec<Run>> = vec![Vec::new()];
    for run in runs {
        for (i, part) in run.text.split('\t').enumerate() {
            if i > 0 {
                segments.push(Vec::new());
            }
            // Notes et renvoi (M4.7) : seulement sur le premier morceau,
            // sinon la note serait émise à chaque segment. Un run à
            // texte vide porteur d'une note ou d'un renvoi est conservé.
            let carries = i == 0
                && (run.footnote.is_some()
                    || run.endnote.is_some()
                    || run.cross_ref.is_some()
                    || run.field.is_some());
            if !part.is_empty() || carries {
                let mut piece = run.clone();
                piece.text = part.to_string();
                if i > 0 {
                    piece.footnote = None;
                    piece.endnote = None;
                    piece.cross_ref = None;
                    piece.field = None;
                }
                segments.last_mut().unwrap().push(piece);
            }
        }
    }
    segments
}

/// Runs du segment tronqués au séparateur décimal (virgule ou point),
/// pour l'alignement decimal : la partie entière finit au taquet.
fn decimal_prefix(runs: &[Run]) -> Vec<Run> {
    let mut out = Vec::new();
    for run in runs {
        match run.text.find([',', '.']) {
            Some(pos) => {
                if pos > 0 {
                    let mut piece = run.clone();
                    piece.text = run.text[..pos].to_string();
                    piece.footnote = None;
                    piece.endnote = None;
                    piece.cross_ref = None;
                    piece.field = None;
                    out.push(piece);
                }
                return out;
            }
            None => {
                let mut piece = run.clone();
                piece.footnote = None;
                piece.endnote = None;
                piece.cross_ref = None;
                piece.field = None;
                out.push(piece);
            }
        }
    }
    out
}

/// Paragraphe à tabulations (M4.5) : Typst n'a pas de taquets natifs,
/// le saut est calculé en `context` par mesure des segments
/// (`measure`), comme Word : prochain taquet au-delà de la position
/// courante, alignement left/center/right/decimal du segment suivant,
/// points de conduite en `repeat`. Sans taquet (ou au-delà du dernier),
/// saut au prochain multiple de 12,7 mm. Conçu pour les lignes courtes
/// (libellé/valeur) : si un segment se replie sur plusieurs lignes, la
/// mesure non repliée clampe le saut à 0 et l'audit géométrique signale
/// tout dépassement réel.
fn tabbed_paragraph_code(
    gen: &mut Gen,
    runs: &[Run],
    tab_stops: &[TabStop],
    initial_offset_mm: f64,
    allow_breaks: bool,
) -> String {
    let segments = split_tab_segments(runs);
    let mut code = String::from("#context {\n");
    for (i, segment) in segments.iter().enumerate() {
        code.push_str(&format!(
            "let seg{i} = [{}];\n",
            gen.runs_code(segment, allow_breaks)
        ));
        if i > 0 {
            let prefix = decimal_prefix(segment);
            code.push_str(&format!(
                "let dec{i} = [{}];\n",
                gen.runs_code(&prefix, allow_breaks)
            ));
        }
    }
    let positions = tab_stops
        .iter()
        .map(|s| format!("{}mm", num(s.position_mm)))
        .collect::<Vec<_>>()
        .join(", ");
    let aligns = tab_stops
        .iter()
        .map(|s| typst_string(s.align()))
        .collect::<Vec<_>>()
        .join(", ");
    let leaders = tab_stops
        .iter()
        .map(|s| typst_string(s.leader()))
        .collect::<Vec<_>>()
        .join(", ");
    // Tableaux Typst à un élément : virgule finale requise.
    let array = |items: &str, count: usize| {
        if count == 1 {
            format!("({items},)")
        } else {
            format!("({items})")
        }
    };
    code.push_str(&format!(
        "let stops = {};\nlet stopAligns = {};\nlet stopLeaders = {};\n",
        array(&positions, tab_stops.len()),
        array(&aligns, tab_stops.len()),
        array(&leaders, tab_stops.len())
    ));
    code.push_str(&format!(
        "let cum = {}mm;\nlet idx = 0;\nlet out = seg0;\ncum += measure(seg0).width;\n",
        num(initial_offset_mm)
    ));
    for i in 1..segments.len() {
        code.push_str(&format!(
            "while idx < stops.len() and stops.at(idx) <= cum + 0.5mm {{ idx += 1 }}\n\
             let target = if idx < stops.len() {{ stops.at(idx) }} else {{ calc.ceil((cum + 0.5mm) / 12.7mm) * 12.7mm }};\n\
             let tabAlign = if idx < stops.len() {{ stopAligns.at(idx) }} else {{ \"left\" }};\n\
             let leader = if idx < stops.len() {{ stopLeaders.at(idx) }} else {{ \"none\" }};\n\
             let nextW = measure(seg{i}).width;\n\
             let decW = measure(dec{i}).width;\n\
             let start = if tabAlign == \"right\" {{ target - nextW }} else if tabAlign == \"center\" {{ target - nextW / 2 }} else if tabAlign == \"decimal\" {{ target - decW }} else {{ target }};\n\
             let jump = calc.max(0mm, start - cum);\n\
             if leader == \"dot\" and jump > 2mm {{ out += box(width: jump, repeat(gap: 0.6mm)[.]) }} else if leader == \"hyphen\" and jump > 2mm {{ out += box(width: jump, repeat(gap: 0.6mm)[\\-]) }} else if leader == \"underscore\" and jump > 2mm {{ out += box(width: jump, repeat(gap: 0mm)[\\_]) }} else {{ out += h(jump) }}\n\
             out += seg{i};\n\
             cum += jump + nextW;\n\
             if idx < stops.len() {{ idx += 1 }}\n"
        ));
    }
    code.push_str("out\n}");
    code
}

/// Échappe le texte pour le mode markup Typst.
fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(
            ch,
            '\\' | '#' | '*' | '_' | '`' | '$' | '@' | '<' | '>' | '[' | ']' | '{' | '}' | '~'
        ) {
            out.push('\\');
        }
        out.push(if ch == '\n' { ' ' } else { ch });
    }
    out
}

fn typst_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn num(v: f64) -> String {
    let v = (v * 10000.0).round() / 10000.0;
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

// ---------------------------------------------------------------- géométrie

fn mm(v: Abs) -> f64 {
    v.to_mm()
}

fn union(a: BBox, b: BBox) -> BBox {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let r = a.right().max(b.right());
    let bot = a.bottom().max(b.bottom());
    BBox {
        x,
        y,
        width: r - x,
        height: bot - y,
    }
}

fn intersect(a: BBox, b: BBox) -> BBox {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let r = a.right().min(b.right());
    let bot = a.bottom().min(b.bottom());
    BBox {
        x,
        y,
        width: (r - x).max(0.0),
        height: (bot - y).max(0.0),
    }
}

fn xform(b: BBox, ts: Transform) -> BBox {
    let corners = [
        (b.x, b.y),
        (b.x + b.width, b.y),
        (b.x, b.y + b.height),
        (b.x + b.width, b.y + b.height),
    ];
    let pts: Vec<(f64, f64)> = corners
        .iter()
        .map(|(x, y)| {
            let pt = Point::new(Abs::mm(*x), Abs::mm(*y)).transform(ts);
            (mm(pt.x), mm(pt.y))
        })
        .collect();
    let x0 = pts.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let x1 = pts.iter().map(|p| p.0).fold(f64::MIN, f64::max);
    let y0 = pts.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    let y1 = pts.iter().map(|p| p.1).fold(f64::MIN, f64::max);
    BBox {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

type RowFrags = BTreeMap<String, BTreeMap<(i64, usize), (BBox, bool)>>;

struct Walker<'a> {
    world: &'a PagetteWorld,
    /// Plages triées par longueur croissante : le plus interne gagne
    /// (ligne de tableau avant tableau, bloc interne avant colonnes).
    ranges: &'a [RangeInfo],
    frags: BTreeMap<String, BTreeMap<usize, BBox>>,
    /// Items texte bruts par bloc : (page, bbox), fusionnés en lignes après.
    text_items: BTreeMap<String, Vec<(usize, BBox)>>,
    /// Fragments de lignes de tableau : bloc → (ligne, page) → bbox.
    row_frags: RowFrags,
    clipped: Vec<ClippedItem>,
    /// Blocs sommaire dans l'ordre du document. Les entrées d'un sommaire
    /// portent le Span des titres : sans garde, elles pollueraient la bbox
    /// des titres. Dans un Tag `outline`, tout est attribué au sommaire.
    toc_ids: Vec<String>,
    outline_seen: usize,
    tag_stack: Vec<TagCtx>,
    /// Zones de notes de bas de page (M4.7) : (bloc, page) -> emprise.
    notes: BTreeMap<(String, usize), BBox>,
}

/// Contexte d'une balise d'introspection Typst (M4.7).
enum TagCtx {
    /// Entrées d'un sommaire : attribuées au bloc sommaire.
    Toc(String),
    /// Zone de note de bas de page : mesurée à part, hors lignes et
    /// fragments du bloc porteur.
    Footnote,
    Other,
}

impl Walker<'_> {
    /// Résout le bloc (et la ligne de tableau) d'un Span.
    fn resolve(&self, span: Span) -> Option<(String, Option<(i64, bool)>)> {
        if span.is_detached() {
            return None;
        }
        if let Some(TagCtx::Toc(toc_id)) = self
            .tag_stack
            .iter()
            .rev()
            .find(|t| matches!(t, TagCtx::Toc(_)))
        {
            return Some((toc_id.clone(), None));
        }
        let range = self.world.range(span)?;
        for info in self.ranges {
            if range.start >= info.range.start && range.start < info.range.end {
                return Some((info.id.clone(), info.row));
            }
        }
        None
    }

    fn in_footnote(&self) -> bool {
        self.tag_stack.iter().any(|t| matches!(t, TagCtx::Footnote))
    }

    fn attribute(&mut self, span: Span, page: usize, bbox: BBox, clip: Option<BBox>) {
        if bbox.width <= 0.0 && bbox.height <= 0.0 {
            return;
        }
        let Some((id, row)) = self.resolve(span) else {
            return;
        };
        // Zone de note de bas de page (M4.7) : emprise mesurée à part
        // (inspect, page presque vide), clip toujours signalé, mais
        // ni fragment ni ligne du bloc porteur — sinon la note en bas
        // de page fausserait veuves/orphelines et hauteur de contenu.
        if self.in_footnote() {
            if let Some(clip) = clip {
                let left = (clip.x - bbox.x).max(0.0);
                let right = (bbox.right() - clip.right()).max(0.0);
                let top = (clip.y - bbox.y).max(0.0);
                let bottom = (bbox.bottom() - clip.bottom()).max(0.0);
                if left.max(right).max(top).max(bottom) > 0.5 {
                    self.clipped.push(ClippedItem {
                        block: id.clone(),
                        page,
                        bbox_mm: bbox,
                        clipped_left_mm: left,
                        clipped_right_mm: right,
                        clipped_top_mm: top,
                        clipped_bottom_mm: bottom,
                    });
                }
            }
            let visible = clip.map_or(bbox, |c| intersect(bbox, c));
            if visible.width > 0.0 && visible.height > 0.0 {
                self.notes
                    .entry((id, page))
                    .and_modify(|b| *b = union(*b, visible))
                    .or_insert(visible);
            }
            return;
        }
        let visible = clip.map_or(bbox, |c| intersect(bbox, c));
        if let Some(clip) = clip {
            let left = (clip.x - bbox.x).max(0.0);
            let right = (bbox.right() - clip.right()).max(0.0);
            let top = (clip.y - bbox.y).max(0.0);
            let bottom = (bbox.bottom() - clip.bottom()).max(0.0);
            if left.max(right).max(top).max(bottom) > 0.5 {
                self.clipped.push(ClippedItem {
                    block: id.clone(),
                    page,
                    bbox_mm: bbox,
                    clipped_left_mm: left,
                    clipped_right_mm: right,
                    clipped_top_mm: top,
                    clipped_bottom_mm: bottom,
                });
            }
        }
        if visible.width <= 0.0 && visible.height <= 0.0 {
            return;
        }
        self.frags
            .entry(id.clone())
            .or_default()
            .entry(page)
            .and_modify(|b| *b = union(*b, visible))
            .or_insert(visible);
        if let Some((row_index, header)) = row {
            self.row_frags
                .entry(id)
                .or_default()
                .entry((row_index, page))
                .and_modify(|(b, _)| *b = union(*b, visible))
                .or_insert((visible, header));
        }
    }

    fn walk(&mut self, frame: &Frame, page: usize, ts: Transform, clip: Option<BBox>) {
        for (pos, item) in frame.items() {
            match item {
                FrameItem::Group(group) => {
                    let inner = ts
                        .pre_concat(Transform::translate(pos.x, pos.y))
                        .pre_concat(group.transform);
                    let group_clip = group.clip.as_ref().map(|curve| {
                        let b = curve.bbox(None);
                        xform(
                            BBox {
                                x: mm(pos.x) + mm(b.min.x),
                                y: mm(pos.y) + mm(b.min.y),
                                width: mm(b.max.x - b.min.x),
                                height: mm(b.max.y - b.min.y),
                            },
                            ts,
                        )
                    });
                    let clip = match (clip, group_clip) {
                        (Some(a), Some(b)) => Some(intersect(a, b)),
                        (a, b) => a.or(b),
                    };
                    self.walk(&group.frame, page, inner, clip);
                }
                FrameItem::Text(text) => {
                    if let Some(glyph) = text.glyphs.first() {
                        let size = mm(text.size);
                        // pos = ligne de base ; approximation documentée (spike S0).
                        let local = BBox {
                            x: mm(pos.x),
                            y: mm(pos.y) - size * 0.8,
                            width: mm(text.width()),
                            height: size,
                        };
                        let bbox = xform(local, ts);
                        if !self.in_footnote() {
                            if let Some((id, _)) = self.resolve(glyph.span.0) {
                                let visible = clip.map_or(bbox, |c| intersect(bbox, c));
                                if visible.width > 0.0 {
                                    self.text_items.entry(id).or_default().push((page, visible));
                                }
                            }
                        }
                        self.attribute(glyph.span.0, page, bbox, clip);
                    }
                }
                FrameItem::Shape(shape, span) => {
                    let (w, h) = match &shape.geometry {
                        Geometry::Rect(size) => (mm(size.x), mm(size.y)),
                        Geometry::Line(to) => (mm(to.x).abs(), mm(to.y).abs()),
                        Geometry::Curve(curve) => {
                            let b = curve.bbox(shape.stroke.as_ref());
                            (mm(b.max.x - b.min.x), mm(b.max.y - b.min.y))
                        }
                    };
                    let bbox = xform(
                        BBox {
                            x: mm(pos.x),
                            y: mm(pos.y),
                            width: w,
                            height: h,
                        },
                        ts,
                    );
                    self.attribute(*span, page, bbox, clip);
                }
                FrameItem::Image(_, size, span) => {
                    let bbox = xform(
                        BBox {
                            x: mm(pos.x),
                            y: mm(pos.y),
                            width: mm(size.x),
                            height: mm(size.y),
                        },
                        ts,
                    );
                    self.attribute(*span, page, bbox, clip);
                }
                FrameItem::Link(_, _) => {}
                FrameItem::Tag(tag) => match tag {
                    typst::introspection::Tag::Start(content, _) => {
                        match content.elem().name() {
                            "outline" => {
                                let toc_id = self.toc_ids.get(self.outline_seen).cloned();
                                self.outline_seen += 1;
                                self.tag_stack.push(match toc_id {
                                    Some(id) => TagCtx::Toc(id),
                                    None => TagCtx::Other,
                                });
                            }
                            // Entrée de note de bas de page (M4.7).
                            // Entrée de note de bas de page (M4.7) : l'élément
                            // s'appelle « entry », comme les entrées de sommaire ;
                            // le type distingue.
                            "entry" if content.is::<typst::model::FootnoteEntry>() => {
                                self.tag_stack.push(TagCtx::Footnote)
                            }
                            _ => self.tag_stack.push(TagCtx::Other),
                        }
                    }
                    typst::introspection::Tag::End(_, _, _) => {
                        self.tag_stack.pop();
                    }
                },
            }
        }
    }
}

/// Fusionne les items texte d'un bloc en lignes (même page, y proche).
fn merge_lines(items: &[(usize, BBox)]) -> Vec<LineFragment> {
    let mut sorted: Vec<(usize, BBox)> = items.to_vec();
    sorted.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.y.total_cmp(&b.1.y))
            .then(a.1.x.total_cmp(&b.1.x))
    });
    let mut lines: Vec<LineFragment> = Vec::new();
    for (page, bbox) in sorted {
        if let Some(last) = lines.last_mut() {
            if last.page == page && (last.bbox_mm.y - bbox.y).abs() < 1.0 {
                last.bbox_mm = union(last.bbox_mm, bbox);
                continue;
            }
        }
        lines.push(LineFragment {
            page,
            bbox_mm: bbox,
        });
    }
    lines
}

/// Dimensions natives d'une image depuis ses octets (PNG/JPEG/GIF/WebP/SVG).
fn image_measure(bytes: &[u8]) -> ImageMeasure {
    let u32be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let u16le = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]) as u32;
    if bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return ImageMeasure {
            format: "png".into(),
            pixel_width: Some(u32be(&bytes[16..20])),
            pixel_height: Some(u32be(&bytes[20..24])),
        };
    }
    if bytes.len() >= 10 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return ImageMeasure {
            format: "gif".into(),
            pixel_width: Some(u16le(&bytes[6..8])),
            pixel_height: Some(u16le(&bytes[8..10])),
        };
    }
    if bytes.len() >= 30 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        // VP8X : dimensions 24 bits little-endian aux octets 24..30.
        if &bytes[12..16] == b"VP8X" {
            let w = 1 + (bytes[24] as u32 | (bytes[25] as u32) << 8 | (bytes[26] as u32) << 16);
            let h = 1 + (bytes[27] as u32 | (bytes[28] as u32) << 8 | (bytes[29] as u32) << 16);
            return ImageMeasure {
                format: "webp".into(),
                pixel_width: Some(w),
                pixel_height: Some(h),
            };
        }
        return ImageMeasure {
            format: "webp".into(),
            pixel_width: None,
            pixel_height: None,
        };
    }
    if bytes.len() >= 4 && &bytes[..2] == b"\xff\xd8" {
        // JPEG : parcourt les segments jusqu'au SOF.
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xff {
                break;
            }
            let marker = bytes[i + 1];
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if (0xc0..=0xcf).contains(&marker) && marker != 0xc4 && marker != 0xc8 {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                return ImageMeasure {
                    format: "jpeg".into(),
                    pixel_width: Some(w),
                    pixel_height: Some(h),
                };
            }
            if len < 2 {
                break;
            }
            i += 2 + len;
        }
        return ImageMeasure {
            format: "jpeg".into(),
            pixel_width: None,
            pixel_height: None,
        };
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    if head.contains("<svg") {
        return ImageMeasure {
            format: "svg".into(),
            pixel_width: None,
            pixel_height: None,
        };
    }
    ImageMeasure {
        format: "unknown".into(),
        pixel_width: None,
        pixel_height: None,
    }
}

/// Tous les runs d'un bloc (titres, paragraphes, encadrés, listes,
/// cellules de tableau).
fn block_all_runs(block: &Block) -> Vec<Run> {
    let mut runs = block_direct_runs(block);
    // Polices des runs de notes (M4.7) comprises.
    let note_runs: Vec<Run> = runs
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

fn block_direct_runs(block: &Block) -> Vec<Run> {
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
            fn walk(items: &[ListItem], out: &mut Vec<Run>) {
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

/// Police demandée vs embarquées + glyphes non couverts, bloc par bloc.
fn font_measure(doc: &Document) -> FontMeasure {
    let theme = doc.theme.resolve();
    let mut fonts: Vec<Font> = Vec::new();
    let mut available: Vec<String> = Vec::new();
    for data in typst_assets::fonts() {
        let bytes = Bytes::new(data.to_vec());
        let mut index = 0;
        while let Some(font) = Font::new(bytes.clone(), index) {
            let family = font.info().family.clone();
            if !available.contains(&family) {
                available.push(family);
            }
            fonts.push(font);
            index += 1;
        }
    }
    available.sort();
    let missing_family = !available
        .iter()
        .any(|f| f.eq_ignore_ascii_case(&theme.font));
    let mut glyph_missing: Vec<GlyphMissing> = Vec::new();
    let check_text = |block: Option<String>, text: &str, out: &mut Vec<GlyphMissing>| {
        let mut seen: HashSet<char> = HashSet::new();
        for ch in text.chars() {
            if ch.is_whitespace()
                || ch.is_control()
                || ('\u{300}'..='\u{36f}').contains(&ch)
                || ch == '\u{200b}'
                || !seen.insert(ch)
            {
                continue;
            }
            let covered = fonts
                .iter()
                .any(|font| font.info().coverage.contains(ch as u32));
            if !covered {
                out.push(GlyphMissing {
                    block: block.clone(),
                    character: ch.to_string(),
                    codepoint: format!("U+{:04X}", ch as u32),
                });
            }
        }
    };
    for block in doc.iter_blocks() {
        let text = block.plain_text();
        if !text.is_empty() {
            check_text(Some(block.id.clone()), &text, &mut glyph_missing);
        }
    }
    for section in &doc.sections {
        for part in [&section.header, &section.footer].into_iter().flatten() {
            check_text(None, &part.text, &mut glyph_missing);
        }
    }
    // Polices par run (M4.5) : famille demandée absente des embarquées,
    // localisée au bloc. Même famille que le thème absent : le
    // diagnostic thème suffit, pas de doublon par bloc.
    let mut missing_run_fonts: Vec<RunFontMissing> = Vec::new();
    for block in doc.iter_blocks() {
        let mut families: Vec<String> = Vec::new();
        for run in block_all_runs(block) {
            if let Some(family) = &run.font {
                if !families.iter().any(|f| f.eq_ignore_ascii_case(family)) {
                    families.push(family.clone());
                }
            }
        }
        for family in families {
            let known = available.iter().any(|f| f.eq_ignore_ascii_case(&family));
            let same_as_theme = family.eq_ignore_ascii_case(&theme.font);
            if !known && !same_as_theme {
                missing_run_fonts.push(RunFontMissing {
                    block: block.id.clone(),
                    family,
                });
            }
        }
    }
    FontMeasure {
        requested: theme.font,
        available,
        missing_family,
        glyph_missing,
        missing_run_fonts,
    }
}

fn measure(
    world: &PagetteWorld,
    document: &PagedDocument,
    ranges: &[RangeInfo],
    doc: &Document,
    assets: &HashMap<String, Bytes>,
) -> Layout {
    let mut sorted: Vec<RangeInfo> = ranges.to_vec();
    sorted.sort_by_key(|info| info.range.end - info.range.start);
    let toc_ids: Vec<String> = doc
        .iter_blocks()
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Toc { .. }))
        .map(|b| b.id.clone())
        .collect();
    let mut walker = Walker {
        world,
        ranges: &sorted,
        frags: BTreeMap::new(),
        text_items: BTreeMap::new(),
        row_frags: BTreeMap::new(),
        clipped: Vec::new(),
        toc_ids,
        outline_seen: 0,
        tag_stack: Vec::new(),
        notes: BTreeMap::new(),
    };
    for (i, page) in document.pages().iter().enumerate() {
        walker.walk(&page.frame, i + 1, Transform::identity(), None);
    }
    for block in doc.iter_blocks() {
        if let BlockKind::Columns { blocks, .. } = &block.kind {
            let mut pages: BTreeMap<usize, BBox> = BTreeMap::new();
            for inner in blocks {
                if let Some(fragments) = walker.frags.get(&inner.id) {
                    for (page, bbox) in fragments {
                        pages
                            .entry(*page)
                            .and_modify(|b| *b = union(*b, *bbox))
                            .or_insert(*bbox);
                    }
                }
            }
            // Le fragment colonnes couvre toute la zone de texte en
            // largeur (bandes), même si le contenu n'occupe qu'une colonne.
            for bbox in pages.values_mut() {
                bbox.x = doc.page.margins_mm.left;
                bbox.width = doc.page.text_width_mm();
            }
            if !pages.is_empty() {
                walker.frags.insert(block.id.clone(), pages);
            }
        }
    }
    // Contenu par page : blocs attribués, hors conteneurs colonnes et sauts.
    let container_ids: HashSet<String> = doc
        .iter_blocks()
        .iter()
        .filter(|b| {
            matches!(
                b.kind,
                BlockKind::Columns { .. } | BlockKind::PageBreak | BlockKind::ColumnBreak
            )
        })
        .map(|b| b.id.clone())
        .collect();
    // Pages ne portant que la suite d'une note de bas de page (M4.7) :
    // leur contenu est la zone de note, pas une page vide.
    let note_fragments: Vec<NoteFragment> = walker
        .notes
        .iter()
        .map(|((block, page), bbox_mm)| NoteFragment {
            block: block.clone(),
            page: *page,
            bbox_mm: *bbox_mm,
        })
        .collect();
    let page_count = document.pages().len();
    let mut page_content: Vec<PageContent> = (1..=page_count)
        .map(|page| PageContent {
            page,
            bbox_mm: None,
            blocks: Vec::new(),
        })
        .collect();
    for block in doc.iter_blocks() {
        if container_ids.contains(&block.id) {
            continue;
        }
        if let Some(fragments) = walker.frags.get(&block.id) {
            for (page, bbox) in fragments {
                if let Some(content) = page_content.get_mut(page - 1) {
                    content.bbox_mm = Some(match content.bbox_mm {
                        Some(existing) => union(existing, *bbox),
                        None => *bbox,
                    });
                    if !content.blocks.contains(&block.id) {
                        content.blocks.push(block.id.clone());
                    }
                }
            }
        }
    }
    // Dimensions natives des images.
    let mut images: BTreeMap<String, ImageMeasure> = BTreeMap::new();
    for block in doc.iter_blocks() {
        if matches!(block.kind, BlockKind::Image { .. }) {
            if let Some(bytes) = assets.get(&asset_virtual_path(block)) {
                images.insert(block.id.clone(), image_measure(bytes));
            }
        }
    }
    for note in &note_fragments {
        if let Some(content) = page_content.get_mut(note.page - 1) {
            if content.bbox_mm.is_none() {
                content.bbox_mm = Some(note.bbox_mm);
            }
            if !content.blocks.contains(&note.block) {
                content.blocks.push(note.block.clone());
            }
        }
    }
    let (page_width_mm, page_height_mm) = doc.page.dims_mm();
    Layout {
        pages: page_count,
        page_width_mm,
        page_height_mm,
        blocks: walker
            .frags
            .into_iter()
            .map(|(id, pages)| {
                (
                    id,
                    pages
                        .into_iter()
                        .map(|(page, bbox_mm)| Fragment { page, bbox_mm })
                        .collect(),
                )
            })
            .collect(),
        lines: walker
            .text_items
            .iter()
            .map(|(id, items)| (id.clone(), merge_lines(items)))
            .collect(),
        table_rows: walker
            .row_frags
            .into_iter()
            .map(|(id, rows)| {
                (
                    id,
                    rows.into_iter()
                        .map(|((row, page), (bbox_mm, header))| TableRowFragment {
                            row,
                            page,
                            bbox_mm,
                            header,
                        })
                        .collect(),
                )
            })
            .collect(),
        page_content,
        images,
        fonts: font_measure(doc),
        clipped: walker.clipped,
        notes: note_fragments,
    }
}

/// Racine d'espace de travail par défaut pour un document.
pub fn default_root(document_path: &Path) -> PathBuf {
    document_path
        .parent()
        .map(|p| {
            if p.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                p.to_path_buf()
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
}
