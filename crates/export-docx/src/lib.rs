//! Export DOCX éditable de pagette, depuis le même modèle sémantique que le
//! PDF (spec §10). OOXML généré directement, sans dépendance : styles Word
//! réels, sommaire natif (champ TOC + PAGEREF vers les signets des titres),
//! colonnes en vraies sections continues (`w:cols`), listes numérotées,
//! tableaux réels (largeurs résolues, en-tête répété, fusions), en-têtes et
//! pieds avec champs PAGE/NUMPAGES, images embarquées avec texte alternatif.
//!
//! Limites assumées (voir docs/ETAT.md) : la pagination DOCX est recalculée
//! par Word/LibreOffice avec ses polices ; l'audit géométrique reste celui du
//! rendu Typst. Les numéros de page pré-remplis du sommaire viennent donc de
//! la mise en page Typst et Word propose de régénérer le champ à l'ouverture
//! (`w:updateFields`). Colonnes imbriquées dans des colonnes : rendues en
//! flux dans la colonne parente (Word ne sait pas imbriquer les sections).
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use pagette_core::model::{
    caption_fields, cell_presentation, numbering_parts, resolve_column_widths_mm,
    table_borders_resolved, table_cell_positions, Block, BlockKind, CellPresentation, Document,
    ListItem, ListKind, ResolvedBorder, ResolvedCaption, ResolvedList, Run, Theme,
};

struct Rel {
    id: String,
    kind: &'static str,
    target: String,
}

/// Un tronçon du corps partageant les mêmes propriétés de section Word
/// (colonnes, en-tête, pied). Les blocs `columns` et les sections du modèle
/// deviennent des tronçons séparés par des sauts de section continus.
struct Segment<'a> {
    blocks: Vec<&'a Block>,
    columns: u8,
    gutter_mm: f64,
    header_rel: Option<String>,
    footer_rel: Option<String>,
}

struct NumInstance {
    num_id: u32,
    abstract_id: u32,
    start: u32,
}

enum AbstractKind {
    Ordered {
        levels: Vec<String>,
        multilevel: bool,
    },
    Checklist {
        checked: bool,
    },
}

/// Instances d'une liste : principale, et instance « coché » pour une
/// liste à cocher (la principale porte les cases vides).
struct ListNums {
    primary: u32,
    checked: Option<u32>,
}

/// Contexte hérité d'une cellule (M4.6) pour ses blocs imbriqués.
#[derive(Clone, Default)]
struct BlockCtx {
    force_bold: bool,
    force_color: Option<String>,
    cell_align: Option<String>,
    in_cell: bool,
}

struct Builder<'a> {
    doc: &'a Document,
    theme: Theme,
    root: &'a Path,
    rels: Vec<Rel>,
    media: Vec<(String, Vec<u8>)>,
    next_rel: usize,
    /// Page (mise en page Typst) de chaque bloc, pour pré-remplir le sommaire.
    block_pages: &'a BTreeMap<String, usize>,
    /// Signet Word par identifiant de bloc : (nom, id numérique).
    bookmarks: HashMap<String, (String, u32)>,
    /// Instances de numérotation (M4.6) : une par bloc liste, sauf
    /// reprise qui réutilise l'instance de la liste reprise.
    num_instances: Vec<NumInstance>,
    /// Définitions de numérotation dédiées (formats, cases à cocher).
    abstracts: Vec<(u32, AbstractKind)>,
    next_num: u32,
    next_abstract: u32,
    /// Listes résolues par le modèle (formats, départ, reprise).
    resolved_lists: std::collections::HashMap<String, ResolvedList>,
    /// Instance de numérotation principale par bloc liste, pour les
    /// reprises ultérieures.
    list_num_ids: HashMap<String, u32>,
    /// Largeur de texte disponible dans le tronçon courant (colonne incluse).
    current_width_mm: f64,
    current_columns: u8,
    /// Légendes numérotées résolues (M4.7).
    captions: HashMap<String, ResolvedCaption>,
    /// Signet autour de « Figure 1 » (champ SEQ compris) pour REF (M4.7).
    caption_label_bookmarks: HashMap<String, (String, u32)>,
    /// Signet autour du texte de légende pour REF text (M4.7).
    caption_text_bookmarks: HashMap<String, (String, u32)>,
    /// Notes de bas de page collectées à l'émission (M4.7) :
    /// (id OOXML, runs). Les ids 0-2 sont les séparateurs Word.
    footnotes: Vec<(u32, Vec<Run>)>,
    /// Notes de fin collectées à l'émission (M4.7).
    endnotes: Vec<(u32, Vec<Run>)>,
    next_footnote_id: u32,
    next_endnote_id: u32,
    has_footnotes: bool,
    has_endnotes: bool,
}

/// Exporte le document en DOCX. `block_pages` donne la page de chaque bloc
/// dans la mise en page auditée (rendu Typst) ; elle sert uniquement à
/// pré-remplir les entrées du sommaire avant régénération du champ par Word.
pub fn export_docx(
    doc: &Document,
    root: &Path,
    block_pages: &BTreeMap<String, usize>,
) -> Result<Vec<u8>, String> {
    // Champs et variables (M4.8) : résolution native partagée avec le
    // PDF et l'audit ; les champs Word restent natifs (DATE, TITLE,
    // DOCVARIABLE, MERGEFIELD, IF…) avec résultat pré-rempli.
    // Idempotent sur un document déjà résolu (publipostage).
    let resolved = pagette_core::fields::resolve_document(
        doc,
        &pagette_core::fields::ResolveOptions::default(),
    )
    .document;
    let doc = &resolved;
    let mut builder = Builder {
        doc,
        theme: doc.theme.resolve(),
        root,
        rels: Vec::new(),
        media: Vec::new(),
        next_rel: 1,
        block_pages,
        bookmarks: HashMap::new(),
        num_instances: Vec::new(),
        abstracts: Vec::new(),
        next_num: 1,
        next_abstract: 2,
        resolved_lists: doc.resolved_lists(),
        list_num_ids: HashMap::new(),
        current_width_mm: doc.page.text_width_mm(),
        current_columns: 1,
        captions: doc.resolved_captions(),
        caption_label_bookmarks: HashMap::new(),
        caption_text_bookmarks: HashMap::new(),
        footnotes: Vec::new(),
        endnotes: Vec::new(),
        next_footnote_id: 3,
        next_endnote_id: 3,
        has_footnotes: !doc.footnotes().is_empty(),
        has_endnotes: !doc.endnotes().is_empty(),
    };
    builder.assign_bookmarks();
    let document_xml = builder.document_xml()?;
    // Parties notes natives (M4.7), relations déclarées avant document_rels.
    let footnotes_xml = if builder.has_footnotes {
        builder.add_rel(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes",
            "footnotes.xml".into(),
        );
        Some(builder.notes_xml(false))
    } else {
        None
    };
    let endnotes_xml = if builder.has_endnotes {
        builder.add_rel(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes",
            "endnotes.xml".into(),
        );
        Some(builder.notes_xml(true))
    } else {
        None
    };
    let mut parts: Vec<(String, Vec<u8>)> = vec![
        (
            "[Content_Types].xml".into(),
            content_types(&builder).into_bytes(),
        ),
        ("_rels/.rels".into(), root_rels().into_bytes()),
        ("word/document.xml".into(), document_xml.into_bytes()),
        ("word/styles.xml".into(), builder.styles_xml().into_bytes()),
        (
            "word/numbering.xml".into(),
            builder.numbering_xml().into_bytes(),
        ),
        (
            "word/settings.xml".into(),
            builder.settings_xml().into_bytes(),
        ),
        (
            "word/_rels/document.xml.rels".into(),
            builder.document_rels().into_bytes(),
        ),
        ("docProps/core.xml".into(), builder.core_xml().into_bytes()),
    ];
    if let Some(xml) = footnotes_xml {
        parts.push(("word/footnotes.xml".into(), xml.into_bytes()));
    }
    if let Some(xml) = endnotes_xml {
        parts.push(("word/endnotes.xml".into(), xml.into_bytes()));
    }
    for (i, section) in doc.sections.iter().enumerate() {
        if let Some(header) = &section.header {
            parts.push((
                format!("word/header{}.xml", i + 1),
                builder.header_footer_xml(header, true).into_bytes(),
            ));
        }
        if let Some(footer) = &section.footer {
            parts.push((
                format!("word/footer{}.xml", i + 1),
                builder.header_footer_xml(footer, false).into_bytes(),
            ));
        }
    }
    for (name, bytes) in builder.media {
        parts.push((format!("word/media/{name}"), bytes));
    }
    Ok(zip_stored(&parts))
}

impl<'a> Builder<'a> {
    fn add_rel(&mut self, kind: &'static str, target: String) -> String {
        let id = format!("rId{}", self.next_rel);
        self.next_rel += 1;
        self.rels.push(Rel {
            id: id.clone(),
            kind,
            target,
        });
        id
    }

    /// Signets : tous les titres (cibles du sommaire et des renvois) plus
    /// tout bloc visé par un lien interne. Noms `_TocNNNNNN` comme Word :
    /// courts, valides quel que soit l'identifiant du bloc.
    fn assign_bookmarks(&mut self) {
        let mut targets: HashSet<String> = HashSet::new();
        fn scan_runs(runs: &[Run], targets: &mut HashSet<String>) {
            for run in runs {
                if let Some(link) = &run.link {
                    if let Some(id) = link.strip_prefix('#') {
                        targets.insert(id.to_string());
                    }
                }
                if let Some(cross_ref) = &run.cross_ref {
                    targets.insert(cross_ref.target.clone());
                }
            }
        }
        fn scan_items(items: &[ListItem], targets: &mut HashSet<String>) {
            for item in items {
                scan_runs(&item.runs(), targets);
                scan_items(item.children(), targets);
            }
        }
        for block in self.doc.iter_blocks() {
            match &block.kind {
                BlockKind::Heading { runs, .. }
                | BlockKind::Paragraph { runs, .. }
                | BlockKind::Callout { runs, .. } => scan_runs(runs, &mut targets),
                BlockKind::List { items, .. } => scan_items(items, &mut targets),
                BlockKind::Table { header, rows, .. } => {
                    for cell in header.iter().chain(rows.iter().flatten()) {
                        scan_runs(&cell.runs(), &mut targets);
                    }
                }
                _ => {}
            }
        }
        let mut next = 0u32;
        for block in self.doc.iter_blocks() {
            let is_heading = matches!(block.kind, BlockKind::Heading { .. });
            // Légendes numérotées (M4.7) : signet principal pour
            // PAGEREF et les entrées de table des figures/tableaux.
            let is_caption = self.captions.contains_key(&block.id);
            if is_heading || is_caption || targets.contains(&block.id) {
                next += 1;
                self.bookmarks
                    .insert(block.id.clone(), (format!("_Toc{next:06}"), next));
            }
        }
        // Signets de légende (M4.7) : étiquette+numéro et texte, pour
        // les champs REF des renvois, comme Word (« _Ref… »).
        for block in self.doc.iter_blocks() {
            if self.captions.contains_key(&block.id) {
                next += 1;
                self.caption_label_bookmarks
                    .insert(block.id.clone(), (format!("_Ref{next:06}"), next));
                next += 1;
                self.caption_text_bookmarks
                    .insert(block.id.clone(), (format!("_Ref{next:06}"), next));
            }
        }
    }

    fn bookmark_pair(
        bookmarks: &HashMap<String, (String, u32)>,
        block_id: &str,
    ) -> (String, String) {
        match bookmarks.get(block_id) {
            Some((name, id)) => (
                format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"{name}\"/>"),
                format!("<w:bookmarkEnd w:id=\"{id}\"/>"),
            ),
            None => (String::new(), String::new()),
        }
    }

    fn bookmark_start(&self, block_id: &str) -> String {
        match self.bookmarks.get(block_id) {
            Some((name, id)) => {
                format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"{name}\"/>")
            }
            None => String::new(),
        }
    }

    fn bookmark_end(&self, block_id: &str) -> String {
        match self.bookmarks.get(block_id) {
            Some((_, id)) => format!("<w:bookmarkEnd w:id=\"{id}\"/>"),
            None => String::new(),
        }
    }

    fn document_xml(&mut self) -> Result<String, String> {
        // Relations d'en-tête/pied par section du modèle, déclarées avant le corps.
        let mut section_rels: Vec<(Option<String>, Option<String>)> = Vec::new();
        for (i, section) in self.doc.sections.iter().enumerate() {
            let header = section.header.as_ref().map(|_| {
                self.add_rel(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header",
                    format!("header{}.xml", i + 1),
                )
            });
            let footer = section.footer.as_ref().map(|_| {
                self.add_rel(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer",
                    format!("footer{}.xml", i + 1),
                )
            });
            section_rels.push((header, footer));
        }
        for (kind, target) in [
            ("styles", "styles.xml"),
            ("numbering", "numbering.xml"),
            ("settings", "settings.xml"),
        ] {
            self.add_rel(
                match kind {
                    "styles" => {
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles"
                    }
                    "numbering" => {
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering"
                    }
                    _ => {
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings"
                    }
                },
                target.into(),
            );
        }

        let segments = self.segments(&section_rels);
        let mut body = String::new();
        let last = segments.len() - 1;
        for (i, segment) in segments.iter().enumerate() {
            self.current_columns = segment.columns;
            self.current_width_mm = self.segment_width_mm(segment.columns, segment.gutter_mm);
            for block in &segment.blocks {
                body.push_str(&self.block_xml(block)?);
            }
            let sect_pr = self.sect_pr_xml(segment, i != last);
            if i == last {
                body.push_str(&sect_pr);
            } else {
                // Saut de section continu : sectPr porté par un paragraphe
                // quasi invisible (corps 1 pt, interligne exact minimal).
                body.push_str(&format!(
                    "<w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>\
                     <w:rPr><w:sz w:val=\"2\"/></w:rPr>{sect_pr}</w:pPr></w:p>"
                ));
            }
        }
        Ok(format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
             xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
             xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
             xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
             <w:body>{body}</w:body></w:document>"
        ))
    }

    /// Découpe le corps en tronçons de section Word. Un bloc `columns`
    /// devient un tronçon multi-colonnes ; le reste suit les colonnes de
    /// page de sa section. Les tronçons vides sont abandonnés (leur
    /// en-tête/pied n'aurait aucune page à porter).
    fn segments(&self, section_rels: &[(Option<String>, Option<String>)]) -> Vec<Segment<'a>> {
        let mut segments: Vec<Segment> = Vec::new();
        for (i, section) in self.doc.sections.iter().enumerate() {
            let base_columns = section.columns.unwrap_or(1).clamp(1, 3);
            let mut current: Vec<&Block> = Vec::new();
            let flush = |blocks: &mut Vec<&'a Block>,
                         columns: u8,
                         gutter_mm: f64,
                         segments: &mut Vec<Segment<'a>>| {
                if !blocks.is_empty() {
                    segments.push(Segment {
                        blocks: std::mem::take(blocks),
                        columns,
                        gutter_mm,
                        header_rel: section_rels[i].0.clone(),
                        footer_rel: section_rels[i].1.clone(),
                    });
                }
            };
            for block in &section.blocks {
                if let BlockKind::Columns {
                    count,
                    gutter_mm,
                    blocks,
                } = &block.kind
                {
                    flush(&mut current, base_columns, 8.0, &mut segments);
                    let mut inner: Vec<&Block> = blocks.iter().collect();
                    flush(
                        &mut inner,
                        (*count).clamp(1, 3),
                        gutter_mm.unwrap_or(8.0),
                        &mut segments,
                    );
                } else {
                    current.push(block);
                }
            }
            flush(&mut current, base_columns, 8.0, &mut segments);
        }
        if segments.is_empty() {
            segments.push(Segment {
                blocks: Vec::new(),
                columns: 1,
                gutter_mm: 8.0,
                header_rel: section_rels.first().and_then(|r| r.0.clone()),
                footer_rel: section_rels.first().and_then(|r| r.1.clone()),
            });
        }
        segments
    }

    fn segment_width_mm(&self, columns: u8, gutter_mm: f64) -> f64 {
        let text = self.doc.page.text_width_mm();
        if columns > 1 {
            (text - (columns as f64 - 1.0) * gutter_mm) / columns as f64
        } else {
            text
        }
    }

    fn sect_pr_xml(&self, segment: &Segment, continuous: bool) -> String {
        let (w, h) = self.doc.page.dims_mm();
        let m = self.doc.page.margins_mm;
        let mut out = String::from("<w:sectPr>");
        if let Some(id) = &segment.header_rel {
            out.push_str(&format!(
                "<w:headerReference w:type=\"default\" r:id=\"{id}\"/>"
            ));
        }
        if let Some(id) = &segment.footer_rel {
            out.push_str(&format!(
                "<w:footerReference w:type=\"default\" r:id=\"{id}\"/>"
            ));
        }
        // Notes natives (M4.7) : bas de page décimal, fin de document
        // en chiffres romains minuscules, comme le PDF.
        if self.has_footnotes {
            out.push_str(
                "<w:footnotePr><w:pos w:val=\"pageBottom\"/><w:numFmt w:val=\"decimal\"/></w:footnotePr>",
            );
        }
        if self.has_endnotes {
            out.push_str(
                "<w:endnotePr><w:pos w:val=\"docEnd\"/><w:numFmt w:val=\"lowerRoman\"/></w:endnotePr>",
            );
        }
        if continuous {
            out.push_str("<w:type w:val=\"continuous\"/>");
        }
        out.push_str(&format!(
            "<w:pgSz w:w=\"{}\" w:h=\"{}\"{} /><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"708\" w:footer=\"708\"/>",
            twips(w),
            twips(h),
            if self.doc.page.landscape { " w:orient=\"landscape\"" } else { "" },
            twips(m.top),
            twips(m.right),
            twips(m.bottom),
            twips(m.left)
        ));
        if segment.columns > 1 {
            out.push_str(&format!(
                "<w:cols w:num=\"{}\" w:space=\"{}\" w:equalWidth=\"1\"/>",
                segment.columns,
                twips(segment.gutter_mm)
            ));
        } else {
            // Explicite : referme les colonnes du tronçon précédent.
            out.push_str("<w:cols w:num=\"1\" w:space=\"0\"/>");
        }
        out.push_str("</w:sectPr>");
        out
    }

    fn block_xml(&mut self, block: &Block) -> Result<String, String> {
        self.block_xml_ctx(block, &BlockCtx::default())
    }

    fn block_xml_ctx(&mut self, block: &Block, ctx: &BlockCtx) -> Result<String, String> {
        let theme = self.theme.clone();
        Ok(match &block.kind {
            BlockKind::Heading {
                level,
                text,
                runs,
                keep_with_next,
                ..
            } => {
                let runs = if runs.is_empty() {
                    vec![Run::plain(text.clone())]
                } else {
                    runs.clone()
                };
                let keep_next = if *keep_with_next == Some(false) {
                    ""
                } else {
                    "<w:keepNext/>"
                };
                format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"Heading{}\"/>{keep_next}<w:keepLines/></w:pPr>{}{}{}</w:p>",
                    level.min(&4),
                    self.bookmark_start(&block.id),
                    self.runs_xml(&runs),
                    self.bookmark_end(&block.id)
                )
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
                ..
            } => {
                let jc = match align.as_deref().or(ctx.cell_align.as_deref()) {
                    Some("center") => "<w:jc w:val=\"center\"/>",
                    Some("right") => "<w:jc w:val=\"right\"/>",
                    Some("left") => "<w:jc w:val=\"left\"/>",
                    _ => "<w:jc w:val=\"both\"/>",
                };
                let widow = if *widow_orphan_control == Some(false) {
                    "<w:widowControl w:val=\"0\"/>"
                } else {
                    "<w:widowControl/>"
                };
                let keep_lines = if *keep_together == Some(true) {
                    "<w:keepLines/>"
                } else {
                    ""
                };
                // Typographie fine (M4.5), ordre OOXML CT_PPr :
                // keepLines, widowControl, tabs, spacing, ind, jc.
                let mut tabs = String::new();
                if !tab_stops.is_empty() {
                    tabs.push_str("<w:tabs>");
                    for stop in tab_stops {
                        let leader = match stop.leader() {
                            "none" => String::new(),
                            leader => format!(" w:leader=\"{leader}\""),
                        };
                        tabs.push_str(&format!(
                            "<w:tab w:val=\"{}\"{leader} w:pos=\"{}\"/>",
                            stop.align(),
                            twips(stop.position_mm)
                        ));
                    }
                    tabs.push_str("</w:tabs>");
                }
                // En cellule (M4.6), pas d'espace après par défaut.
                let space_after_owned = if ctx.in_cell && space_after_pt.is_none() {
                    Some(0.0)
                } else {
                    *space_after_pt
                };
                let space_after_pt = &space_after_owned;
                let mut spacing = String::new();
                if space_before_pt.is_some() || space_after_pt.is_some() || line_spacing.is_some() {
                    spacing.push_str("<w:spacing");
                    if let Some(before) = space_before_pt {
                        spacing
                            .push_str(&format!(" w:before=\"{}\"", (before * 20.0).round() as i64));
                    }
                    if let Some(after) = space_after_pt {
                        spacing
                            .push_str(&format!(" w:after=\"{}\"", (after * 20.0).round() as i64));
                    }
                    if let Some(multiple) = line_spacing {
                        spacing.push_str(&format!(
                            " w:line=\"{}\" w:lineRule=\"auto\"",
                            (multiple * 240.0).round() as i64
                        ));
                    }
                    spacing.push_str("/>");
                }
                let mut ind = String::new();
                if indent_left_mm.is_some()
                    || indent_right_mm.is_some()
                    || first_line_indent_mm.is_some()
                    || hanging_indent_mm.is_some()
                {
                    ind.push_str("<w:ind");
                    if let Some(left) = indent_left_mm {
                        ind.push_str(&format!(" w:left=\"{}\"", twips(*left)));
                    }
                    if let Some(right) = indent_right_mm {
                        ind.push_str(&format!(" w:right=\"{}\"", twips(*right)));
                    }
                    if let Some(first) = first_line_indent_mm.filter(|v| *v > 0.0) {
                        ind.push_str(&format!(" w:firstLine=\"{}\"", twips(first)));
                    }
                    if let Some(hanging) = hanging_indent_mm.filter(|v| *v > 0.0) {
                        ind.push_str(&format!(" w:hanging=\"{}\"", twips(hanging)));
                    }
                    ind.push_str("/>");
                }
                format!(
                    "<w:p><w:pPr>{keep_lines}{widow}{tabs}{spacing}{ind}{jc}</w:pPr>{}{}{}</w:p>",
                    self.bookmark_start(&block.id),
                    self.runs_xml_ctx(runs, ctx),
                    self.bookmark_end(&block.id)
                )
            }
            BlockKind::List { items, .. } => {
                let nums = self.register_list(block);
                let mut out = String::new();
                if self.bookmarks.contains_key(&block.id) {
                    out.push_str(&self.bookmark_paragraph(&block.id));
                }
                self.list_xml(items, &nums, 0, ctx, &mut out);
                out
            }
            BlockKind::Table { .. } => {
                // Légende de tableau (M4.7) au-dessus par défaut ;
                // le signet principal vit dans le paragraphe de
                // légende quand il y en a un.
                let caption = self.caption_xml(block, "left");
                let position = self
                    .captions
                    .get(&block.id)
                    .map(|c| c.position.clone())
                    .unwrap_or_else(|| "above".into());
                let mut out = String::new();
                if caption.is_none() && self.bookmarks.contains_key(&block.id) {
                    out.push_str(&self.bookmark_paragraph(&block.id));
                }
                if position != "below" {
                    if let Some(caption) = &caption {
                        out.push_str(caption);
                    }
                }
                out.push_str(&self.table_xml(block)?);
                if position == "below" {
                    if let Some(caption) = &caption {
                        out.push_str(caption);
                    }
                }
                out
            }
            BlockKind::Image { .. } => {
                let mut out = String::new();
                if self.caption_xml(block, "center").is_none()
                    && self.bookmarks.contains_key(&block.id)
                {
                    out.push_str(&self.bookmark_paragraph(&block.id));
                }
                out.push_str(&self.image_xml(block)?);
                out
            }
            BlockKind::Callout {
                kind, text, runs, ..
            } => {
                let mut runs = if runs.is_empty() {
                    vec![Run::plain(text.clone())]
                } else {
                    runs.clone()
                };
                let (fill, border) = match kind.as_str() {
                    "warning" => ("FDF3E3".to_string(), "B26A00".to_string()),
                    "quote" => {
                        for run in &mut runs {
                            run.italic = true;
                        }
                        (hex(&theme.surface), hex(&theme.muted))
                    }
                    _ => (hex(&theme.surface), hex(&theme.accent)),
                };
                let width = twips(self.current_width_mm);
                format!(
                    "<w:tbl><w:tblPr><w:tblW w:w=\"{width}\" w:type=\"dxa\"/>\
                     <w:tblBorders>\
                     <w:top w:val=\"nil\" w:sz=\"0\" w:color=\"auto\"/>\
                     <w:left w:val=\"single\" w:sz=\"20\" w:color=\"{border}\"/>\
                     <w:bottom w:val=\"nil\" w:sz=\"0\" w:color=\"auto\"/>\
                     <w:right w:val=\"nil\" w:sz=\"0\" w:color=\"auto\"/>\
                     <w:insideH w:val=\"nil\" w:sz=\"0\" w:color=\"auto\"/>\
                     <w:insideV w:val=\"nil\" w:sz=\"0\" w:color=\"auto\"/></w:tblBorders>\
                     <w:tblLayout w:type=\"fixed\"/></w:tblPr>\
                     <w:tblGrid><w:gridCol w:w=\"{width}\"/></w:tblGrid>\
                     <w:tr><w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/>\
                     <w:shd w:fill=\"{fill}\"/>\
                     <w:tcMar><w:top w:w=\"200\" w:type=\"dxa\"/><w:left w:w=\"200\" w:type=\"dxa\"/>\
                     <w:bottom w:w=\"200\" w:type=\"dxa\"/><w:right w:w=\"200\" w:type=\"dxa\"/></w:tcMar>\
                     </w:tcPr><w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr>{}{}{}</w:p></w:tc></w:tr></w:tbl>{}",
                    self.bookmark_start(&block.id),
                    self.runs_xml(&runs),
                    self.bookmark_end(&block.id),
                    spacer_paragraph()
                )
            }
            BlockKind::Columns { blocks, .. } => {
                // Colonnes imbriquées dans un tronçon : Word ne sait pas
                // imbriquer les sections, flux séquentiel dans la colonne
                // parente (limite documentée dans docs/ETAT.md).
                let mut out = String::new();
                for inner in blocks {
                    out.push_str(&self.block_xml_ctx(inner, ctx)?);
                }
                out
            }
            BlockKind::Toc { title, depth, .. } => self.toc_xml(block, title.as_deref(), *depth),
            BlockKind::CaptionList { kind, title, .. } => {
                self.caption_list_xml(block, kind.as_deref(), title.as_deref())
            }
            // Notes de fin natives (M4.7) : Word les place en fin de
            // document (endnotes.xml) ; le bloc ne rend que son signet
            // éventuel. Le titre n'existe qu'en PDF (limite documentée).
            BlockKind::Endnotes { .. } => {
                if self.bookmarks.contains_key(&block.id) {
                    self.bookmark_paragraph(&block.id)
                } else {
                    String::new()
                }
            }
            BlockKind::PageBreak => "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>".into(),
            BlockKind::ColumnBreak => {
                // Hors colonnes, un saut de colonne vaut saut de page.
                let kind = if self.current_columns > 1 {
                    "column"
                } else {
                    "page"
                };
                format!("<w:p><w:r><w:br w:type=\"{kind}\"/></w:r></w:p>")
            }
        })
    }

    /// Paragraphe quasi invisible portant le signet d'un bloc sans
    /// paragraphe propre (liste, tableau, image visés par un renvoi).
    fn bookmark_paragraph(&self, block_id: &str) -> String {
        format!(
            "<w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>\
             <w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr>{}{}</w:p>",
            self.bookmark_start(block_id),
            self.bookmark_end(block_id)
        )
    }

    /// Champ Word complet (début, instruction, séparateur, résultat
    /// pré-rempli, fin), chaque run portant le même rPr.
    fn field_xml(instr: &str, result: &str, r_pr: &str) -> String {
        let r_pr = if r_pr.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{r_pr}</w:rPr>")
        };
        format!(
            "<w:r>{r_pr}<w:fldChar w:fldCharType=\"begin\"/></w:r>\
             <w:r>{r_pr}<w:instrText xml:space=\"preserve\"> {instr} </w:instrText></w:r>\
             <w:r>{r_pr}<w:fldChar w:fldCharType=\"separate\"/></w:r>\
             <w:r>{r_pr}<w:t xml:space=\"preserve\">{}</w:t></w:r>\
             <w:r>{r_pr}<w:fldChar w:fldCharType=\"end\"/></w:r>",
            esc_text(result)
        )
    }

    /// Paragraphe de légende (M4.7), style Caption. Numérotée :
    /// signet principal, signet d'étiquette autour de « Figure » +
    /// champ SEQ, signet de texte autour de la légende libre — les
    /// trois cibles des renvois REF/PAGEREF, comme Word. Libre :
    /// texte seul. `None` sans légende ni numérotation.
    fn caption_xml(&mut self, block: &Block, align: &str) -> Option<String> {
        let (caption, _, _, _) = caption_fields(block)?;
        let resolved = self.captions.get(&block.id).cloned();
        if resolved.is_none() && caption.is_none() {
            return None;
        }
        let jc = format!("<w:jc w:val=\"{align}\"/>");
        let keep_next = if align == "left" { "<w:keepNext/>" } else { "" };
        let mut inner = self.bookmark_start(&block.id);
        match &resolved {
            Some(resolved) => {
                let (label_start, label_end) =
                    Self::bookmark_pair(&self.caption_label_bookmarks, &block.id);
                let (text_start, text_end) =
                    Self::bookmark_pair(&self.caption_text_bookmarks, &block.id);
                inner.push_str(&label_start);
                inner.push_str(&self.runs_xml(&[Run::plain(format!("{} ", resolved.label))]));
                inner.push_str(&Self::field_xml(
                    &format!("SEQ {} \\* ARABIC", seq_identifier(&resolved.label)),
                    &resolved.number.to_string(),
                    "",
                ));
                inner.push_str(&label_end);
                if let Some(caption) = caption.filter(|c| !c.trim().is_empty()) {
                    inner.push_str(&self.runs_xml(&[Run::plain(" — ")]));
                    inner.push_str(&text_start);
                    inner.push_str(&self.runs_xml(&[Run::plain(caption)]));
                    inner.push_str(&text_end);
                } else {
                    inner.push_str(&text_start);
                    inner.push_str(&text_end);
                }
            }
            None => {
                inner.push_str(&self.runs_xml(&[Run::plain(caption.unwrap_or_default())]));
            }
        }
        inner.push_str(&self.bookmark_end(&block.id));
        Some(format!(
            "<w:p><w:pPr><w:pStyle w:val=\"Caption\"/>{keep_next}{jc}</w:pPr>{inner}</w:p>"
        ))
    }

    /// Table des figures/tableaux native (M4.7) : champ
    /// `TOC \c "Figure"` (ou l'étiquette), entrées pré-remplies en
    /// style Table of Figures, lien et PAGEREF comme le sommaire.
    fn caption_list_xml(
        &mut self,
        block: &Block,
        kind: Option<&str>,
        title: Option<&str>,
    ) -> String {
        let list_kind = kind.unwrap_or("figures");
        let default_title = if list_kind == "tables" {
            "Table des tableaux"
        } else {
            "Table des figures"
        };
        let mut out = format!(
            "<w:p><w:pPr><w:pStyle w:val=\"TOCHeading\"/><w:keepNext/></w:pPr>{}{}{}</w:p>",
            self.bookmark_start(&block.id),
            self.runs_xml(&[Run::plain(title.unwrap_or(default_title))]),
            self.bookmark_end(&block.id)
        );
        let entries = self.doc.caption_entries(list_kind);
        let seq_name = entries
            .first()
            .map(|(_, caption)| seq_identifier(&caption.label))
            .unwrap_or_else(|| {
                if list_kind == "tables" {
                    "Tableau".into()
                } else {
                    "Figure".into()
                }
            });
        let field_open = format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
             <w:r><w:instrText xml:space=\"preserve\"> TOC \\c \"{seq_name}\" \\h \\z </w:instrText></w:r>\
             <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>"
        );
        let field_close = "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";
        if entries.is_empty() {
            out.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"TableofFigures\"/></w:pPr>{field_open}\
                 <w:r><w:t>{}</w:t></w:r>{field_close}</w:p>",
                if list_kind == "tables" {
                    "Aucun tableau numéroté."
                } else {
                    "Aucune figure numérotée."
                }
            ));
            return out;
        }
        let last = entries.len() - 1;
        for (i, (id, caption)) in entries.iter().enumerate() {
            let (bookmark, _) = self.bookmarks.get(id).cloned().unwrap_or_default();
            let page = self
                .block_pages
                .get(id)
                .map(|p| p.to_string())
                .unwrap_or_default();
            out.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"TableofFigures\"/></w:pPr>{}\
                 <w:hyperlink w:anchor=\"{bookmark}\" w:history=\"1\">\
                 <w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>\
                 <w:r><w:tab/></w:r>{}\
                 </w:hyperlink>{}</w:p>",
                if i == 0 { field_open.as_str() } else { "" },
                esc_text(&caption.full_text()),
                Self::field_xml(&format!("PAGEREF {bookmark} \\h"), &page, ""),
                if i == last { field_close } else { "" }
            ));
        }
        out
    }

    /// Partie footnotes.xml / endnotes.xml native (M4.7) :
    /// séparateurs Word (ids 0-2) puis chaque note en style
    /// FootnoteText/EndnoteText avec sa marque de référence.
    fn notes_xml(&mut self, endnotes: bool) -> String {
        let (root, style, ref_style, ref_elem) = if endnotes {
            ("endnotes", "EndnoteText", "EndnoteReference", "endnoteRef")
        } else {
            (
                "footnotes",
                "FootnoteText",
                "FootnoteReference",
                "footnoteRef",
            )
        };
        let elem = if endnotes { "endnote" } else { "footnote" };
        let separator = format!(
            "<w:{elem} w:type=\"separator\" w:id=\"0\"><w:p><w:r><w:separator/></w:r></w:p></w:{elem}>\
             <w:{elem} w:type=\"continuationSeparator\" w:id=\"1\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{elem}>\
             <w:{elem} w:type=\"continuationNotice\" w:id=\"2\"><w:p><w:r><w:t>(suite)</w:t></w:r></w:p></w:{elem}>"
        );
        let notes = if endnotes {
            self.endnotes.clone()
        } else {
            self.footnotes.clone()
        };
        let mut out = separator;
        for (id, runs) in &notes {
            out.push_str(&format!(
                "<w:{elem} w:id=\"{id}\"><w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr>\
                 <w:r><w:rPr><w:rStyle w:val=\"{ref_style}\"/></w:rPr><w:{ref_elem}/></w:r>\
                 <w:r><w:t xml:space=\"preserve\"> </w:t></w:r>{}</w:p></w:{elem}>",
                self.runs_xml(runs)
            ));
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <w:{root} xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{out}</w:{root}>"
        )
    }

    /// Sommaire natif : titre en style TOC Heading (hors sommaire), puis
    /// champ TOC dont le résultat pré-rempli liste chaque titre en style
    /// TOC n, lien interne vers son signet et PAGEREF pour le numéro.
    fn toc_xml(&mut self, block: &Block, title: Option<&str>, depth: Option<u8>) -> String {
        let depth = depth.unwrap_or(2).clamp(1, 4);
        let mut out = format!(
            "<w:p><w:pPr><w:pStyle w:val=\"TOCHeading\"/><w:keepNext/></w:pPr>{}{}{}</w:p>",
            self.bookmark_start(&block.id),
            self.runs_xml(&[Run::plain(title.unwrap_or("Sommaire"))]),
            self.bookmark_end(&block.id)
        );
        let entries: Vec<(&Block, u8, String)> = self
            .doc
            .iter_blocks()
            .into_iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Heading {
                    level, text, runs, ..
                } if *level <= depth => {
                    let label = if runs.is_empty() {
                        text.clone()
                    } else {
                        runs.iter().map(|r| r.text.as_str()).collect()
                    };
                    Some((b, *level, label))
                }
                _ => None,
            })
            .collect();
        let field_open = format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
             <w:r><w:instrText xml:space=\"preserve\"> TOC \\o \"1-{depth}\" \\h \\z \\u </w:instrText></w:r>\
             <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>"
        );
        let field_close = "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";
        if entries.is_empty() {
            out.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"TOC1\"/></w:pPr>{field_open}\
                 <w:r><w:t>Aucun titre.</w:t></w:r>{field_close}</w:p>"
            ));
            return out;
        }
        let last = entries.len() - 1;
        for (i, (heading, level, label)) in entries.iter().enumerate() {
            let (bookmark, _) = self.bookmarks.get(&heading.id).cloned().unwrap_or_default();
            let page = self
                .block_pages
                .get(&heading.id)
                .map(|p| p.to_string())
                .unwrap_or_default();
            out.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"TOC{level}\"/></w:pPr>{}\
                 <w:hyperlink w:anchor=\"{bookmark}\" w:history=\"1\">\
                 <w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>\
                 <w:r><w:tab/></w:r>\
                 <w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
                 <w:r><w:instrText xml:space=\"preserve\"> PAGEREF {bookmark} \\h </w:instrText></w:r>\
                 <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
                 <w:r><w:t>{page}</w:t></w:r>\
                 <w:r><w:fldChar w:fldCharType=\"end\"/></w:r>\
                 </w:hyperlink>{}</w:p>",
                if i == 0 { field_open.as_str() } else { "" },
                esc_text(label),
                if i == last { field_close } else { "" }
            ));
        }
        out
    }

    /// Enregistre l'instance de numérotation d'une liste (M4.6).
    /// Reprise : réutilise le numId de la liste reprise, comme Word
    /// « Continuer la numérotation » ; départ : startOverride.
    fn register_list(&mut self, block: &Block) -> ListNums {
        let spec = self.resolved_lists.get(&block.id).cloned();
        let Some(spec) = spec else {
            let num_id = self.next_num;
            self.next_num += 1;
            self.num_instances.push(NumInstance {
                num_id,
                abstract_id: 0,
                start: 1,
            });
            return ListNums {
                primary: num_id,
                checked: None,
            };
        };
        if let Some(target) = &spec.continue_of {
            if let Some(num_id) = self.list_num_ids.get(target).copied() {
                self.list_num_ids.insert(block.id.clone(), num_id);
                return ListNums {
                    primary: num_id,
                    checked: None,
                };
            }
        }
        let make_instance = |builder: &mut Self, abstract_id: u32, start: u32| -> u32 {
            let num_id = builder.next_num;
            builder.next_num += 1;
            builder.num_instances.push(NumInstance {
                num_id,
                abstract_id,
                start,
            });
            num_id
        };
        let nums = match spec.kind {
            ListKind::Bullet => ListNums {
                primary: make_instance(self, 0, 1),
                checked: None,
            },
            ListKind::Checklist => {
                let unchecked_abstract = self.next_abstract;
                self.next_abstract += 1;
                self.abstracts.push((
                    unchecked_abstract,
                    AbstractKind::Checklist { checked: false },
                ));
                let checked_abstract = self.next_abstract;
                self.next_abstract += 1;
                self.abstracts
                    .push((checked_abstract, AbstractKind::Checklist { checked: true }));
                ListNums {
                    primary: make_instance(self, unchecked_abstract, 1),
                    checked: Some(make_instance(self, checked_abstract, 1)),
                }
            }
            ListKind::Ordered if spec.pro => {
                let abstract_id = self.next_abstract;
                self.next_abstract += 1;
                self.abstracts.push((
                    abstract_id,
                    AbstractKind::Ordered {
                        levels: spec.levels.clone(),
                        multilevel: spec.multilevel,
                    },
                ));
                ListNums {
                    primary: make_instance(self, abstract_id, spec.start),
                    checked: None,
                }
            }
            ListKind::Ordered => ListNums {
                primary: make_instance(self, 1, 1),
                checked: None,
            },
        };
        self.list_num_ids.insert(block.id.clone(), nums.primary);
        nums
    }

    fn list_xml(
        &mut self,
        items: &[ListItem],
        nums: &ListNums,
        level: u32,
        ctx: &BlockCtx,
        out: &mut String,
    ) {
        for item in items {
            // Liste à cocher : l'instance porte le symbole ☐ ou ☑.
            let num_id = if item.checked() {
                nums.checked.unwrap_or(nums.primary)
            } else {
                nums.primary
            };
            let spacing = if ctx.in_cell {
                "<w:spacing w:after=\"0\"/>"
            } else {
                ""
            };
            out.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:numPr>\
                 <w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{num_id}\"/></w:numPr>{spacing}</w:pPr>{}</w:p>",
                self.runs_xml_ctx(&item.runs(), ctx)
            ));
            self.list_xml(item.children(), nums, (level + 1).min(2), ctx, out);
        }
    }

    fn table_xml(&mut self, table: &Block) -> Result<String, String> {
        let BlockKind::Table {
            columns,
            header,
            rows,
            repeat_header,
            row_breakable,
            ..
        } = &table.kind
        else {
            return Ok(String::new());
        };
        let theme = self.theme.clone();
        let format = table.table_format().unwrap();
        let widths = resolve_column_widths_mm(columns, self.current_width_mm);
        let total = twips(widths.iter().sum::<f64>());
        let style_id = match format.style.as_str() {
            "banded" => "PagetteBanded",
            "minimal" => "PagetteMinimal",
            "plain" => "PagettePlain",
            _ => "TableGrid",
        };
        let mut out = format!("<w:tbl><w:tblPr><w:tblStyle w:val=\"{style_id}\"/>");
        out.push_str(&format!(
            "<w:tblW w:w=\"{total}\" w:type=\"dxa\"/><w:tblInd w:w=\"0\" w:type=\"dxa\"/>"
        ));
        // Bordures de grille résolues (M4.6) ; la mise en forme directe
        // par cellule ci-dessous garantit le même rendu sous LibreOffice.
        let grid_borders = table_borders_resolved(&theme, table);
        out.push_str("<w:tblBorders>");
        for (side, border) in ["top", "left", "bottom", "right", "insideH", "insideV"]
            .iter()
            .zip([
                &grid_borders[0],
                &grid_borders[3],
                &grid_borders[2],
                &grid_borders[1],
                &grid_borders[4],
                &grid_borders[5],
            ])
        {
            out.push_str(&border_xml(side, border));
        }
        out.push_str("</w:tblBorders>");
        let first_row = format.header_row && !header.is_empty();
        out.push_str(&format!(
            "<w:tblLayout w:type=\"fixed\"/>\
             <w:tblCellMar><w:top w:w=\"60\" w:type=\"dxa\"/><w:left w:w=\"120\" w:type=\"dxa\"/>\
             <w:bottom w:w=\"60\" w:type=\"dxa\"/><w:right w:w=\"120\" w:type=\"dxa\"/></w:tblCellMar>\
             <w:tblLook w:firstRow=\"{}\" w:lastRow=\"{}\" w:firstColumn=\"0\" w:lastColumn=\"0\" \
             w:noHBand=\"{}\" w:noVBand=\"1\"/>\
             </w:tblPr>",
            u8::from(first_row),
            u8::from(format.total_row && !rows.is_empty()),
            u8::from(!format.banded_rows)
        ));
        out.push_str("<w:tblGrid>");
        for width in &widths {
            out.push_str(&format!("<w:gridCol w:w=\"{}\"/>", twips(*width)));
        }
        out.push_str("</w:tblGrid>");

        // Lignes positionnées (fusions comprises) ; `pending` suit les
        // cellules couvertes par un rowspan pour émettre les
        // continuations vMerge que Word exige, avec la présentation de
        // la cellule d'origine (fond et bordures du fusionné).
        let positions = table_cell_positions(columns, header, rows);
        let row_count = positions.len();
        let mut pending: Vec<Option<(u32, u32, CellPresentation)>> = vec![None; columns.len()];
        for row_positions in &positions {
            let is_header = row_positions.first().map(|p| p.is_header).unwrap_or(false);
            let mut row = String::from("<w:tr>");
            let mut tr_pr = String::new();
            if is_header || *row_breakable == Some(false) {
                tr_pr.push_str("<w:cantSplit/>");
            }
            if is_header && *repeat_header {
                tr_pr.push_str("<w:tblHeader w:val=\"true\"/>");
            }
            if !tr_pr.is_empty() {
                row.push_str(&format!("<w:trPr>{tr_pr}</w:trPr>"));
            }
            let mut col = 0usize;
            let mut next_position = 0usize;
            while col < columns.len() {
                if let Some((remaining, span, presentation)) = pending[col].clone() {
                    let span = span.min((columns.len() - col) as u32).max(1);
                    let width: f64 = widths[col..col + span as usize].iter().sum();
                    row.push_str(&format!(
                        "<w:tc>{}<w:p/></w:tc>",
                        tc_pr_xml(width, span, Some(false), &presentation)
                    ));
                    for slot in pending.iter_mut().skip(col).take(span as usize) {
                        *slot = if remaining > 1 {
                            Some((remaining - 1, span, presentation.clone()))
                        } else {
                            None
                        };
                    }
                    col += span as usize;
                    continue;
                }
                let Some(position) = row_positions.get(next_position) else {
                    break;
                };
                next_position += 1;
                let cell = position.cell;
                let span = cell.colspan().min((columns.len() - col) as u32).max(1);
                let width: f64 = widths[col..col + span as usize].iter().sum();
                let presentation =
                    cell_presentation(&theme, table, position, row_count, rows.len());
                if cell.rowspan() > 1 {
                    for slot in pending.iter_mut().skip(col).take(span as usize) {
                        *slot = Some((cell.rowspan() - 1, span, presentation.clone()));
                    }
                }
                let v_merge = if cell.rowspan() > 1 { Some(true) } else { None };
                row.push_str("<w:tc>");
                row.push_str(&tc_pr_xml(width, span, v_merge, &presentation));
                if cell.blocks().is_empty() {
                    let align = cell
                        .align()
                        .or_else(|| columns.get(position.col).and_then(|c| c.align.as_deref()))
                        .unwrap_or("left");
                    let jc = match align {
                        "center" => "<w:jc w:val=\"center\"/>",
                        "right" => "<w:jc w:val=\"right\"/>",
                        "justify" => "<w:jc w:val=\"both\"/>",
                        _ => "",
                    };
                    let ctx = BlockCtx {
                        force_bold: presentation.bold,
                        force_color: presentation.text_color.clone(),
                        cell_align: None,
                        in_cell: true,
                    };
                    row.push_str(&format!(
                        "<w:p><w:pPr><w:spacing w:after=\"0\"/>{jc}</w:pPr>{}</w:p>",
                        self.runs_xml_ctx(&cell.runs(), &ctx)
                    ));
                } else {
                    // Contenu riche en cellule (M4.6) : blocs imbriqués,
                    // largeur utile de la cellule pour les tableaux et
                    // images internes, présentation héritée.
                    let ctx = BlockCtx {
                        force_bold: presentation.bold,
                        force_color: presentation.text_color.clone(),
                        cell_align: cell
                            .align()
                            .or_else(|| columns.get(position.col).and_then(|c| c.align.as_deref()))
                            .map(str::to_string),
                        in_cell: true,
                    };
                    let saved_width = self.current_width_mm;
                    self.current_width_mm = (width - 12.0 * 25.4 / 72.0).max(1.0);
                    let mut content = String::new();
                    for inner in cell.blocks() {
                        content.push_str(&self.block_xml_ctx(inner, &ctx)?);
                    }
                    self.current_width_mm = saved_width;
                    // Word exige un paragraphe en fin de cellule.
                    if content.ends_with("</w:tbl>") || content.is_empty() {
                        content.push_str("<w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr></w:p>");
                    }
                    row.push_str(&content);
                }
                row.push_str("</w:tc>");
                col += span as usize;
            }
            row.push_str("</w:tr>");
            out.push_str(&row);
        }
        out.push_str("</w:tbl>");
        out.push_str(spacer_paragraph());
        Ok(out)
    }

    fn image_xml(&mut self, block: &Block) -> Result<String, String> {
        let BlockKind::Image {
            src,
            alt,
            caption,
            width_mm,
            height_mm,
            ..
        } = &block.kind
        else {
            return Ok(String::new());
        };
        let (src, alt, caption, width_mm, height_mm) = (
            src.as_str(),
            alt.as_str(),
            caption.as_deref(),
            *width_mm,
            *height_mm,
        );
        let root = self
            .root
            .canonicalize()
            .map_err(|e| format!("espace de travail illisible : {e}"))?;
        let canonical = root
            .join(src)
            .canonicalize()
            .map_err(|_| format!("image introuvable : {src}"))?;
        if !canonical.starts_with(&root) {
            return Err(format!("image hors espace de travail : {src}"));
        }
        let bytes =
            std::fs::read(&canonical).map_err(|e| format!("image illisible {src} : {e}"))?;
        let ext = canonical
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase();
        let name = format!("image{}.{}", self.media.len() + 1, ext);
        let rel_id = self.add_rel(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            format!("media/{name}"),
        );
        let (natural_w, natural_h) = image_dimensions(&bytes).unwrap_or((800, 600));
        let width =
            width_mm.unwrap_or_else(|| (natural_w as f64 * 25.4 / 96.0).min(self.current_width_mm));
        let height =
            height_mm.unwrap_or_else(|| width * natural_h as f64 / natural_w.max(1) as f64);
        let cx = (width * 36000.0) as u64;
        let cy = (height * 36000.0) as u64;
        self.media.push((name, bytes));
        let base_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(src);
        let image_para = format!(
            "<w:p><w:pPr><w:spacing w:after=\"60\"/><w:jc w:val=\"center\"/></w:pPr><w:r><w:drawing>\
             <wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
             <wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
             <wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>\
             <wp:docPr id=\"{}\" name=\"{}\" descr=\"{}\" title=\"{}\"/>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
             <pic:pic><pic:nvPicPr><pic:cNvPr id=\"0\" name=\"{}\" descr=\"{}\"/><pic:cNvPicPr/></pic:nvPicPr>\
             <pic:blipFill><a:blip r:embed=\"{rel_id}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
             <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>\
             </wp:inline></w:drawing></w:r></w:p>",
            self.media.len(),
            esc_attr(base_name),
            esc_attr(alt),
            esc_attr(caption.unwrap_or(alt)),
            esc_attr(base_name),
            esc_attr(alt)
        );
        // Légende (M4.7) sous l'image par défaut, au-dessus sur demande.
        let caption_para = self.caption_xml(block, "center");
        let position = self
            .captions
            .get(&block.id)
            .map(|c| c.position.clone())
            .unwrap_or_else(|| "below".into());
        let out = match (caption_para, position.as_str()) {
            (Some(caption), "above") => format!("{caption}{image_para}"),
            (Some(caption), _) => format!("{image_para}{caption}"),
            (None, _) => image_para,
        };
        Ok(out)
    }

    fn runs_xml(&mut self, runs: &[Run]) -> String {
        self.runs_xml_colored(runs, None, false)
    }

    fn runs_xml_ctx(&mut self, runs: &[Run], ctx: &BlockCtx) -> String {
        self.runs_xml_colored(runs, ctx.force_color.as_deref(), ctx.force_bold)
    }

    fn runs_xml_colored(&mut self, runs: &[Run], color: Option<&str>, force_bold: bool) -> String {
        let mut out = String::new();
        for run in runs {
            let link = run.link.as_deref();
            // Ordre OOXML CT_RPr : rStyle, rFonts, b, i, smallCaps,
            // strike, color, sz, u, shd, vertAlign.
            let mut r_pr = String::new();
            if link.is_some() {
                r_pr.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
            }
            // Police explicite du run (M4.5), sinon mono pour le code.
            let font = run.font.as_deref().or(if run.code {
                Some("DejaVu Sans Mono")
            } else {
                None
            });
            if let Some(font) = font {
                let font = esc_attr(font);
                r_pr.push_str(&format!(
                    "<w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:cs=\"{font}\"/>"
                ));
            }
            if run.bold || force_bold {
                r_pr.push_str("<w:b/>");
            }
            if run.italic {
                r_pr.push_str("<w:i/>");
            }
            if run.small_caps {
                r_pr.push_str("<w:smallCaps/>");
            }
            if run.strikethrough {
                r_pr.push_str("<w:strike/>");
            }
            // Couleur du run (M4.5) prioritaire sur la couleur forcée
            // (en-tête de tableau blanc).
            let effective_color = run.color.as_deref().map(hex).or_else(|| color.map(hex));
            if let Some(color) = effective_color {
                r_pr.push_str(&format!("<w:color w:val=\"{color}\"/>"));
            }
            if let Some(pt) = run.size_pt {
                let half = half_points(pt);
                r_pr.push_str(&format!(
                    "<w:sz w:val=\"{half}\"/><w:szCs w:val=\"{half}\"/>"
                ));
            }
            if link.is_some() || run.underline {
                r_pr.push_str("<w:u w:val=\"single\"/>");
            }
            // Surlignage couleur libre (M4.5) en ombrage w:shd, prioritaire
            // sur l'ombrage du code.
            if let Some(highlight) = &run.highlight {
                r_pr.push_str(&format!(
                    "<w:shd w:val=\"clear\" w:fill=\"{}\"/>",
                    hex(highlight)
                ));
            } else if run.code {
                r_pr.push_str(&format!(
                    "<w:shd w:val=\"clear\" w:fill=\"{}\"/>",
                    hex(&self.theme.surface)
                ));
            }
            if run.superscript {
                r_pr.push_str("<w:vertAlign w:val=\"superscript\"/>");
            }
            if run.subscript {
                r_pr.push_str("<w:vertAlign w:val=\"subscript\"/>");
            }
            // Tabulations (M4.5) : \t devient <w:tab/>, les taquets du
            // paragraphe (ou le taquet par défaut) font le saut.
            let mut content = String::new();
            for (i, part) in run.text.split('\t').enumerate() {
                if i > 0 {
                    content.push_str("<w:tab/>");
                }
                if !part.is_empty() {
                    content.push_str(&format!(
                        "<w:t xml:space=\"preserve\">{}</w:t>",
                        esc_text(part)
                    ));
                }
            }
            if content.is_empty() {
                content.push_str("<w:t xml:space=\"preserve\"></w:t>");
            }
            let r_pr_xml = if r_pr.is_empty() {
                String::new()
            } else {
                format!("<w:rPr>{r_pr}</w:rPr>")
            };
            // Renvoi croisé (M4.7) : champ REF/PAGEREF natif dans un
            // lien interne, résultat pré-rempli depuis le modèle et la
            // pagination Typst. Cible cassée : « ? » visible.
            let mut run_xml = if let Some(field) = &run.field {
                self.field_run_xml(field, &r_pr)
            } else if let Some(cross_ref) = &run.cross_ref {
                self.cross_ref_xml(cross_ref, &r_pr)
            } else {
                format!("<w:r>{r_pr_xml}{content}</w:r>")
            };
            // Références de notes (M4.7) après le texte du run.
            if let Some(note) = &run.footnote {
                let id = self.next_footnote_id;
                self.next_footnote_id += 1;
                self.footnotes.push((id, note.runs()));
                run_xml.push_str(&format!(
                    "<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr>\
                     <w:footnoteReference w:id=\"{id}\"/></w:r>"
                ));
            }
            if let Some(note) = &run.endnote {
                let id = self.next_endnote_id;
                self.next_endnote_id += 1;
                self.endnotes.push((id, note.runs()));
                run_xml.push_str(&format!(
                    "<w:r><w:rPr><w:rStyle w:val=\"EndnoteReference\"/></w:rPr>\
                     <w:endnoteReference w:id=\"{id}\"/></w:r>"
                ));
            }
            match link {
                Some(link)
                    if run.cross_ref.is_none() && run.field.is_none() && link.starts_with('#') =>
                {
                    match self.bookmarks.get(&link[1..]) {
                        Some((bookmark, _)) => out.push_str(&format!(
                            "<w:hyperlink w:anchor=\"{bookmark}\" w:history=\"1\">{run_xml}</w:hyperlink>"
                        )),
                        // Cible absente : LINK_BROKEN l'a signalée à l'audit ;
                        // le texte reste, sans lien mort.
                        _ => out.push_str(&run_xml),
                    }
                }
                Some(link) if run.cross_ref.is_none() && run.field.is_none() => {
                    let rel_id = self.add_rel(
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink",
                        link.to_string(),
                    );
                    out.push_str(&format!(
                        "<w:hyperlink r:id=\"{rel_id}\" w:history=\"1\">{run_xml}</w:hyperlink>"
                    ));
                }
                _ => out.push_str(&run_xml),
            }
        }
        out
    }

    /// Champ Word natif (M4.8) : instruction réelle, résultat
    /// pré-rempli depuis la résolution partagée (même texte que le
    /// PDF). Sans instruction Word équivalente (IF contains…), le
    /// résultat résolu est émis en texte.
    fn field_run_xml(&self, field: &pagette_core::model::Field, r_pr: &str) -> String {
        let result = pagette_core::fields::field_display_text(field, self.doc);
        match pagette_core::fields::field_instruction(field, self.doc) {
            Some(instruction) => Self::field_xml(&instruction, &result, r_pr),
            None => {
                let r_pr_xml = if r_pr.is_empty() {
                    String::new()
                } else {
                    format!("<w:rPr>{r_pr}</w:rPr>")
                };
                format!(
                    "<w:r>{r_pr_xml}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    esc_text(&result)
                )
            }
        }
    }

    /// Champ de renvoi croisé (M4.7) : REF vers le signet d'étiquette
    /// ou de texte, PAGEREF vers le signet principal, le tout en lien
    /// interne comme Word. Résultat pré-rempli (modèle + page Typst).
    fn cross_ref_xml(&self, cross_ref: &pagette_core::model::CrossRef, r_pr: &str) -> String {
        let target = cross_ref.target.as_str();
        let main = self.bookmarks.get(target);
        let page = self
            .block_pages
            .get(target)
            .map(|p| p.to_string())
            .unwrap_or_default();
        let resolved = self.captions.get(target);
        let target_block = self.doc.block(target);
        let text_result = match target_block.map(|b| &b.kind) {
            Some(BlockKind::Heading { .. }) => {
                target_block.map(|b| b.plain_text()).unwrap_or_default()
            }
            _ => resolved
                .and_then(|c| c.caption.clone())
                .or_else(|| {
                    target_block
                        .and_then(caption_fields)
                        .and_then(|(caption, ..)| caption.map(str::to_string))
                })
                .unwrap_or_default(),
        };
        let field = match cross_ref.kind() {
            "page" => main.map(|(bookmark, _)| {
                Self::field_xml(&format!("PAGEREF {bookmark} \\h"), &page, r_pr)
            }),
            "text" => {
                let bookmark = match target_block.map(|b| &b.kind) {
                    Some(BlockKind::Heading { .. }) => main,
                    _ => self.caption_text_bookmarks.get(target),
                };
                bookmark
                    .filter(|_| !text_result.trim().is_empty())
                    .map(|(bookmark, _)| {
                        Self::field_xml(&format!("REF {bookmark} \\h"), &text_result, r_pr)
                    })
            }
            "label_page" => match (resolved, self.caption_label_bookmarks.get(target), main) {
                (Some(resolved), Some((label_bookmark, _)), Some((main_bookmark, _))) => {
                    // « , page » hors du champ : à la régénération,
                    // PAGEREF ne remplace que son numéro (sinon
                    // LibreOffice rend « Tableau 11 »).
                    Some(format!(
                        "{}<w:r>{}<w:t xml:space=\"preserve\">, page </w:t></w:r>{}",
                        Self::field_xml(
                            &format!("REF {label_bookmark} \\h"),
                            &resolved.label_text(),
                            r_pr
                        ),
                        if r_pr.is_empty() {
                            String::new()
                        } else {
                            format!("<w:rPr>{r_pr}</w:rPr>")
                        },
                        Self::field_xml(&format!("PAGEREF {main_bookmark} \\h"), &page, r_pr)
                    ))
                }
                _ => None,
            },
            _ => match (resolved, self.caption_label_bookmarks.get(target)) {
                (Some(resolved), Some((label_bookmark, _))) => Some(Self::field_xml(
                    &format!("REF {label_bookmark} \\h"),
                    &resolved.label_text(),
                    r_pr,
                )),
                _ => None,
            },
        };
        match field {
            Some(field) => match main {
                Some((bookmark, _)) => format!(
                    "<w:hyperlink w:anchor=\"{bookmark}\" w:history=\"1\">{field}</w:hyperlink>"
                ),
                None => field,
            },
            None => format!(
                "<w:r>{}<w:t>?</w:t></w:r>",
                if r_pr.is_empty() {
                    String::new()
                } else {
                    format!("<w:rPr>{r_pr}</w:rPr>")
                }
            ),
        }
    }

    fn header_footer_xml(&self, hf: &pagette_core::model::HeaderFooter, is_header: bool) -> String {
        let root = if is_header { "hdr" } else { "ftr" };
        let align = hf
            .align
            .as_deref()
            .unwrap_or(if is_header { "right" } else { "center" });
        let jc = match align {
            "center" => "center",
            "left" => "left",
            _ => "right",
        };
        let font = esc_attr(&self.theme.font);
        let color = hex(&self.theme.muted);
        let small = |text: &str| -> String {
            if text.is_empty() {
                String::new()
            } else {
                format!(
                    "<w:r><w:rPr><w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\"/>\
                     <w:color w:val=\"{color}\"/><w:sz w:val=\"17\"/></w:rPr>\
                     <w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    esc_text(text)
                )
            }
        };
        let mut runs = String::new();
        let mut rest = hf.text.as_str();
        loop {
            let next = ["{page}", "{pages}"]
                .iter()
                .filter_map(|p| rest.find(p).map(|i| (i, *p)))
                .min_by_key(|(i, _)| *i);
            match next {
                None => {
                    runs.push_str(&small(rest));
                    break;
                }
                Some((i, placeholder)) => {
                    runs.push_str(&small(&rest[..i]));
                    let field = if placeholder == "{pages}" {
                        "NUMPAGES"
                    } else {
                        "PAGE"
                    };
                    // Résultat pré-rempli « 1 » : visible avant mise à jour.
                    runs.push_str(&format!(
                        "<w:r><w:rPr><w:color w:val=\"{color}\"/><w:sz w:val=\"17\"/></w:rPr>\
                         <w:fldChar w:fldCharType=\"begin\"/></w:r>\
                         <w:r><w:instrText xml:space=\"preserve\"> {field} </w:instrText></w:r>\
                         <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
                         <w:r><w:rPr><w:color w:val=\"{color}\"/><w:sz w:val=\"17\"/></w:rPr><w:t>1</w:t></w:r>\
                         <w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
                    ));
                    rest = &rest[i + placeholder.len()..];
                }
            }
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <w:{root} xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
             <w:p><w:pPr><w:spacing w:after=\"0\"/><w:jc w:val=\"{jc}\"/></w:pPr>{runs}</w:p></w:{root}>"
        )
    }

    fn styles_xml(&self) -> String {
        let theme = &self.theme;
        let accent = hex(&theme.accent);
        let text = hex(&theme.text);
        let font = esc_attr(&theme.font);
        let lang = lang_tag(&self.doc.metadata.lang);
        let mut styles = String::new();
        styles.push_str(&format!(
            "<w:docDefaults><w:rPrDefault><w:rPr>\
             <w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:cs=\"{font}\"/>\
             <w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/><w:lang w:val=\"{lang}\"/></w:rPr></w:rPrDefault>\
             <w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>\
             </w:docDefaults>",
            half_points(theme.body_pt),
            half_points(theme.body_pt)
        ));
        styles.push_str(&format!(
            "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/>\
             <w:qFormat/><w:pPr><w:widowControl/>\
             <w:spacing w:after=\"160\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr>\
             <w:rPr><w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\"/>\
             <w:color w:val=\"{text}\"/><w:sz w:val=\"{}\"/></w:rPr></w:style>",
            half_points(theme.body_pt)
        ));
        for (level, size) in [
            (1, theme.h1_pt),
            (2, theme.h2_pt),
            (3, theme.h3_pt),
            (4, theme.h4_pt),
        ] {
            styles.push_str(&format!(
                "<w:style w:type=\"paragraph\" w:styleId=\"Heading{level}\">\
                 <w:name w:val=\"heading {level}\"/><w:basedOn w:val=\"Normal\"/>\
                 <w:next w:val=\"Normal\"/><w:uiPriority w:val=\"9\"/><w:qFormat/>\
                 <w:pPr><w:keepNext/><w:keepLines/><w:widowControl/>\
                 <w:spacing w:before=\"320\" w:after=\"120\"/>\
                 <w:outlineLvl w:val=\"{}\"/></w:pPr>\
                 <w:rPr><w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\"/><w:b/>\
                 <w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/></w:rPr></w:style>",
                level - 1,
                if level <= 2 { &accent } else { &text },
                half_points(size)
            ));
        }
        // Titre du sommaire : basé sur Heading 1 mais hors sommaire
        // (outlineLvl 9 = corps de texte), comme le TOC Heading de Word.
        styles.push_str(
            "<w:style w:type=\"paragraph\" w:styleId=\"TOCHeading\">\
             <w:name w:val=\"TOC Heading\"/><w:basedOn w:val=\"Heading1\"/>\
             <w:next w:val=\"Normal\"/><w:uiPriority w:val=\"39\"/><w:qFormat/>\
             <w:pPr><w:keepNext/><w:keepLines/><w:outlineLvl w:val=\"9\"/></w:pPr></w:style>",
        );
        let tab_pos = twips(self.doc.page.text_width_mm());
        for level in 1..=4u32 {
            styles.push_str(&format!(
                "<w:style w:type=\"paragraph\" w:styleId=\"TOC{level}\">\
                 <w:name w:val=\"toc {level}\"/><w:basedOn w:val=\"Normal\"/>\
                 <w:next w:val=\"Normal\"/><w:uiPriority w:val=\"39\"/>\
                 <w:pPr><w:tabs><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"{tab_pos}\"/></w:tabs>\
                 <w:spacing w:after=\"40\" w:line=\"240\" w:lineRule=\"auto\"/>\
                 <w:ind w:left=\"{}\"/></w:pPr>\
                 <w:rPr><w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\"/>\
                 <w:color w:val=\"{text}\"/><w:sz w:val=\"{}\"/></w:rPr></w:style>",
                (level - 1) * 360,
                half_points(theme.body_pt)
            ));
        }
        styles.push_str(
            "<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\">\
             <w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/>\
             <w:qFormat/><w:pPr><w:spacing w:after=\"60\"/></w:pPr></w:style>",
        );
        styles.push_str(&format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"Caption\">\
             <w:name w:val=\"caption\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/>\
             <w:pPr><w:spacing w:before=\"60\" w:after=\"160\"/></w:pPr>\
             <w:rPr><w:i/><w:color w:val=\"{}\"/><w:sz w:val=\"18\"/></w:rPr></w:style>",
            hex(&theme.muted)
        ));
        // Notes et table des figures (M4.7), styles Word usuels.
        let note_size = half_points((theme.body_pt - 2.0).max(7.0));
        for (style_id, name) in [
            ("FootnoteText", "footnote text"),
            ("EndnoteText", "endnote text"),
        ] {
            styles.push_str(&format!(
                "<w:style w:type=\"paragraph\" w:styleId=\"{style_id}\"><w:name w:val=\"{name}\"/>\
                 <w:basedOn w:val=\"Normal\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/>\
                 <w:pPr><w:spacing w:after=\"40\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>\
                 <w:rPr><w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\"/>\
                 <w:sz w:val=\"{note_size}\"/></w:rPr></w:style>"
            ));
        }
        for (style_id, name) in [
            ("FootnoteReference", "footnote reference"),
            ("EndnoteReference", "endnote reference"),
        ] {
            styles.push_str(&format!(
                "<w:style w:type=\"character\" w:styleId=\"{style_id}\"><w:name w:val=\"{name}\"/>\
                 <w:basedOn w:val=\"DefaultParagraphFont\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/>\
                 <w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr></w:style>"
            ));
        }
        styles.push_str(&format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"TableofFigures\">\
             <w:name w:val=\"table of figures\"/><w:basedOn w:val=\"Normal\"/>\
             <w:uiPriority w:val=\"39\"/><w:qFormat/>\
             <w:pPr><w:tabs><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"{tab_pos}\"/></w:tabs>\
             <w:spacing w:after=\"40\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>\
             <w:rPr><w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\"/>\
             <w:color w:val=\"{text}\"/><w:sz w:val=\"{}\"/></w:rPr></w:style>",
            half_points(theme.body_pt)
        ));
        styles.push_str(&format!(
            "<w:style w:type=\"character\" w:styleId=\"Hyperlink\">\
             <w:name w:val=\"Hyperlink\"/><w:uiPriority w:val=\"99\"/>\
             <w:rPr><w:color w:val=\"{accent}\"/><w:u w:val=\"single\"/></w:rPr></w:style>"
        ));
        styles.push_str(
            "<w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/>\
             <w:tblPr><w:tblBorders>\
             <w:top w:val=\"single\" w:sz=\"4\" w:color=\"auto\"/>\
             <w:left w:val=\"single\" w:sz=\"4\" w:color=\"auto\"/>\
             <w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"auto\"/>\
             <w:right w:val=\"single\" w:sz=\"4\" w:color=\"auto\"/>\
             <w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"auto\"/>\
             <w:insideV w:val=\"single\" w:sz=\"4\" w:color=\"auto\"/>\
             </w:tblBorders></w:tblPr></w:style>",
        );
        // Styles de tableau prédéfinis (M4.6) avec formatage
        // conditionnel Word (ligne de titre, zébrage, ligne de total).
        // La mise en forme directe des cellules double ces définitions
        // pour un rendu identique sous LibreOffice.
        let surface = hex(&theme.surface);
        let muted = hex(&theme.muted);
        let first_row_accent = format!(
            "<w:tblStylePr w:type=\"firstRow\"><w:rPr><w:b/><w:color w:val=\"FFFFFF\"/></w:rPr>             <w:tcPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{accent}\"/></w:tcPr></w:tblStylePr>"
        );
        let band = format!(
            "<w:tblStylePr w:type=\"band1Horz\"><w:tcPr>             <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{surface}\"/></w:tcPr></w:tblStylePr>"
        );
        let last_row = format!(
            "<w:tblStylePr w:type=\"lastRow\"><w:rPr><w:b/></w:rPr><w:tcPr>             <w:tcBorders><w:top w:val=\"single\" w:sz=\"8\" w:space=\"0\" w:color=\"{accent}\"/></w:tcBorders>             <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{surface}\"/></w:tcPr></w:tblStylePr>"
        );
        let borders_all = |val: &str, sz: u32, color: &str| -> String {
            ["top", "left", "bottom", "right", "insideH", "insideV"]
                .iter()
                .map(|side| {
                    format!("<w:{side} w:val=\"{val}\" w:sz=\"{sz}\" w:space=\"0\" w:color=\"{color}\"/>")
                })
                .collect()
        };
        styles.push_str(&format!(
            "<w:style w:type=\"table\" w:styleId=\"PagetteBanded\"><w:name w:val=\"Pagette Banded\"/>\
             <w:tblPr><w:tblBorders>{}</w:tblBorders></w:tblPr>{first_row_accent}{band}{last_row}</w:style>",
            borders_all("single", 4, &accent)
        ));
        styles.push_str(&format!(
            "<w:style w:type=\"table\" w:styleId=\"PagetteMinimal\"><w:name w:val=\"Pagette Minimal\"/>\
             <w:tblPr><w:tblBorders>\
             <w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"{muted}\"/>\
             <w:left w:val=\"nil\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>\
             <w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"{muted}\"/>\
             <w:right w:val=\"nil\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>\
             <w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"{muted}\"/>\
             <w:insideV w:val=\"nil\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>\
             </w:tblBorders></w:tblPr>\
             <w:tblStylePr w:type=\"firstRow\"><w:rPr><w:b/></w:rPr><w:tcPr>\
             <w:tcBorders><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"0\" w:color=\"{accent}\"/></w:tcBorders>\
             </w:tcPr></w:tblStylePr>{band}{last_row}</w:style>"
        ));
        styles.push_str(&format!(
            "<w:style w:type=\"table\" w:styleId=\"PagettePlain\"><w:name w:val=\"Pagette Plain\"/>\
             <w:tblPr><w:tblBorders>{}</w:tblBorders></w:tblPr>\
             <w:tblStylePr w:type=\"firstRow\"><w:rPr><w:b/></w:rPr></w:tblStylePr>{band}{last_row}</w:style>",
            borders_all("nil", 0, "auto")
        ));
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{styles}</w:styles>"
        )
    }

    fn numbering_xml(&self) -> String {
        let mut out = String::new();
        // Définitions historiques partagées : 0 puces, 1 décimal.
        for (abstract_id, ordered) in [(0, false), (1, true)] {
            out.push_str(&format!(
                "<w:abstractNum w:abstractNumId=\"{abstract_id}\">\
                 <w:multiLevelType w:val=\"multilevel\"/>\
                 <w:name w:val=\"pagette-{}\"/>",
                if ordered { "ordered" } else { "bullet" }
            ));
            for level in 0..3u32 {
                let (format, text) = if ordered {
                    ("decimal", format!("%{}.", level + 1))
                } else {
                    (
                        "bullet",
                        ["\u{2022}", "\u{2013}", "\u{25aa}"][level as usize].to_string(),
                    )
                };
                out.push_str(&level_xml(level, format, &text, None));
            }
            out.push_str("</w:abstractNum>");
        }
        // Définitions dédiées (M4.6) : formats par niveau, numérotation
        // complète, cases à cocher en symbole de liste.
        for (abstract_id, kind) in &self.abstracts {
            out.push_str(&format!(
                "<w:abstractNum w:abstractNumId=\"{abstract_id}\">\
                 <w:multiLevelType w:val=\"multilevel\"/>"
            ));
            match kind {
                AbstractKind::Ordered { levels, multilevel } => {
                    out.push_str("<w:name w:val=\"pagette-numbered\"/>");
                    for level in 0..3usize {
                        let format = levels.get(level).map(String::as_str).unwrap_or("decimal");
                        let (num_fmt, suffix) = numbering_parts(format);
                        let text = if *multilevel {
                            // « %1.%2) » : suffixe de chaque niveau.
                            (0..=level)
                                .map(|i| {
                                    let f = levels.get(i).map(String::as_str).unwrap_or("decimal");
                                    format!("%{}{}", i + 1, numbering_parts(f).1)
                                })
                                .collect::<String>()
                        } else {
                            format!("%{}{suffix}", level + 1)
                        };
                        out.push_str(&level_xml(level as u32, num_fmt, &text, None));
                    }
                }
                AbstractKind::Checklist { checked } => {
                    out.push_str(&format!(
                        "<w:name w:val=\"pagette-checklist-{}\"/>",
                        if *checked { "checked" } else { "unchecked" }
                    ));
                    let (marker, color) = if *checked {
                        ("\u{2611}", hex(&self.theme.accent))
                    } else {
                        ("\u{2610}", hex(&self.theme.muted))
                    };
                    // Symbole de liste en police symbole : la case reste
                    // un marqueur de liste éditable dans Word, sans
                    // contrôle de formulaire.
                    let r_pr = format!(
                        "<w:rPr><w:rFonts w:ascii=\"Segoe UI Symbol\" w:hAnsi=\"Segoe UI Symbol\"/>\
                         <w:color w:val=\"{color}\"/></w:rPr>"
                    );
                    for level in 0..3u32 {
                        out.push_str(&level_xml(level, "bullet", marker, Some(&r_pr)));
                    }
                }
            }
            out.push_str("</w:abstractNum>");
        }
        for instance in &self.num_instances {
            out.push_str(&format!(
                "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{}\"/>\
                 <w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"{}\"/></w:lvlOverride></w:num>",
                instance.num_id, instance.abstract_id, instance.start
            ));
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{out}</w:numbering>"
        )
    }

    fn settings_xml(&self) -> String {
        // Variables de document (M4.8) : valeurs formatées pour les
        // champs DOCVARIABLE, dans l'ordre des déclarations puis des
        // valeurs non déclarées.
        let mut doc_vars = String::new();
        let mut emitted: Vec<String> = Vec::new();
        let emit = |name: &str, text: &str, out: &mut String| {
            out.push_str(&format!(
                "<w:docVar w:name=\"{}\" w:val=\"{}\"/>",
                esc_attr(name),
                esc_attr(text)
            ));
        };
        let effective = pagette_core::fields::resolve_document(
            self.doc,
            &pagette_core::fields::ResolveOptions::default(),
        )
        .values;
        for def in &self.doc.variables {
            if let Some(value) = effective.get(&def.name) {
                if let Ok(text) = pagette_core::fields::format_value(
                    Some(def),
                    value,
                    &pagette_core::fields::FormatOverride::default(),
                    &self.doc.metadata.lang,
                ) {
                    emit(&def.name, &text, &mut doc_vars);
                    emitted.push(def.name.clone());
                }
            }
        }
        for (name, value) in &effective {
            if !emitted.contains(name) {
                if let Ok(text) = pagette_core::fields::format_value(
                    None,
                    value,
                    &pagette_core::fields::FormatOverride::default(),
                    &self.doc.metadata.lang,
                ) {
                    emit(name, &text, &mut doc_vars);
                }
            }
        }
        let doc_vars = if doc_vars.is_empty() {
            String::new()
        } else {
            format!("<w:docVars>{doc_vars}</w:docVars>")
        };
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
             <w:defaultTabStop w:val=\"720\"/>\
             <w:updateFields w:val=\"true\"/>\
             <w:compat><w:compatSetting w:name=\"compatibilityMode\" \
             w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat>\
             {doc_vars}<w:themeFontLang w:val=\"{}\"/></w:settings>",
            lang_tag(&self.doc.metadata.lang)
        )
    }

    fn document_rels(&self) -> String {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
        );
        for rel in &self.rels {
            let mode = if rel.kind.ends_with("hyperlink") {
                " TargetMode=\"External\""
            } else {
                ""
            };
            out.push_str(&format!(
                "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{} />",
                rel.id,
                rel.kind,
                esc_attr(&rel.target),
                mode
            ));
        }
        out.push_str("</Relationships>");
        out
    }

    fn core_xml(&self) -> String {
        let keywords = if self.doc.metadata.keywords.is_empty() {
            String::new()
        } else {
            format!(
                "<cp:keywords>{}</cp:keywords>",
                esc_text(&self.doc.metadata.keywords.join(", "))
            )
        };
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
             xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
             <dc:title>{}</dc:title><dc:subject>{}</dc:subject>\
             <dc:creator>{}</dc:creator>{keywords}\
             <dc:language>{}</dc:language></cp:coreProperties>",
            esc_text(&self.doc.metadata.title),
            esc_text(self.doc.metadata.subject.as_deref().unwrap_or("")),
            esc_text(self.doc.metadata.author.as_deref().unwrap_or("")),
            esc_text(&lang_tag(&self.doc.metadata.lang))
        )
    }
}

/// Un niveau de numérotation OOXML ; redémarrage après le niveau
/// parent (lvlRestart), retrait suspendu comme Word.
fn level_xml(level: u32, format: &str, text: &str, r_pr: Option<&str>) -> String {
    let restart = if level > 0 {
        format!("<w:lvlRestart w:val=\"{level}\"/>")
    } else {
        String::new()
    };
    format!(
        "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"1\"/>{restart}         <w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{}\"/>         <w:lvlJc w:val=\"left\"/>         <w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr>{}</w:lvl>",
        esc_attr(text),
        720 * (level + 1),
        r_pr.unwrap_or("")
    )
}

/// Une bordure OOXML (M4.6) : `sz` en huitièmes de point.
fn border_xml(side: &str, border: &ResolvedBorder) -> String {
    if border.style == "none" {
        format!("<w:{side} w:val=\"nil\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>")
    } else {
        format!(
            "<w:{side} w:val=\"{}\" w:sz=\"{}\" w:space=\"0\" w:color=\"{}\"/>",
            border.style,
            (border.width_pt * 8.0).round() as i64,
            hex(&border.color)
        )
    }
}

/// Propriétés de cellule (M4.6), ordre OOXML CT_TcPr : tcW, gridSpan,
/// vMerge, tcBorders, shd, vAlign.
fn tc_pr_xml(
    width_mm: f64,
    span: u32,
    v_merge: Option<bool>,
    presentation: &CellPresentation,
) -> String {
    let mut out = format!(
        "<w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>",
        twips(width_mm)
    );
    if span > 1 {
        out.push_str(&format!("<w:gridSpan w:val=\"{span}\"/>"));
    }
    match v_merge {
        Some(true) => out.push_str("<w:vMerge w:val=\"restart\"/>"),
        Some(false) => out.push_str("<w:vMerge/>"),
        None => {}
    }
    out.push_str("<w:tcBorders>");
    for (side, border) in ["top", "left", "bottom", "right"].iter().zip([
        &presentation.borders[0],
        &presentation.borders[3],
        &presentation.borders[2],
        &presentation.borders[1],
    ]) {
        out.push_str(&border_xml(side, border));
    }
    out.push_str("</w:tcBorders>");
    if let Some(fill) = &presentation.fill {
        out.push_str(&format!(
            "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>",
            hex(fill)
        ));
    }
    let v_align = match presentation.vertical_align.as_str() {
        "center" => "center",
        "bottom" => "bottom",
        _ => "top",
    };
    out.push_str(&format!("<w:vAlign w:val=\"{v_align}\"/></w:tcPr>"));
    out
}

/// Paragraphe quasi invisible exigé par Word après un tableau.
fn spacer_paragraph() -> &'static str {
    "<w:p><w:pPr><w:spacing w:after=\"80\" w:line=\"20\" w:lineRule=\"exact\"/>\
     <w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr></w:p>"
}

fn lang_tag(lang: &str) -> String {
    match lang {
        "fr" => "fr-FR".into(),
        "en" => "en-US".into(),
        other => other.to_string(),
    }
}

fn content_types(builder: &Builder) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Default Extension=\"png\" ContentType=\"image/png\"/>\
         <Default Extension=\"jpg\" ContentType=\"image/jpeg\"/>\
         <Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
         <Default Extension=\"gif\" ContentType=\"image/gif\"/>\
         <Default Extension=\"webp\" ContentType=\"image/webp\"/>\
         <Default Extension=\"svg\" ContentType=\"image/svg+xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
         <Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
         <Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>\
         <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>",
    );
    if builder.has_footnotes {
        out.push_str(
            "<Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>",
        );
    }
    if builder.has_endnotes {
        out.push_str(
            "<Override PartName=\"/word/endnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml\"/>",
        );
    }
    for (i, section) in builder.doc.sections.iter().enumerate() {
        if section.header.is_some() {
            out.push_str(&format!(
                "<Override PartName=\"/word/header{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>",
                i + 1
            ));
        }
        if section.footer.is_some() {
            out.push_str(&format!(
                "<Override PartName=\"/word/footer{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>",
                i + 1
            ));
        }
    }
    out.push_str("</Types>");
    out
}

fn root_rels() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
     <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
     <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
     <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
     </Relationships>"
        .into()
}

/// Dimensions naturelles PNG/JPEG/GIF/WebP depuis l'en-tête, sans décodage.
fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some((w, h));
    }
    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let w = u16::from_le_bytes(bytes[6..8].try_into().ok()?) as u32;
        let h = u16::from_le_bytes(bytes[8..10].try_into().ok()?) as u32;
        return Some((w, h));
    }
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        // VP8X : dimensions-1 sur 24 bits petit-boutiste aux octets 24 et 27.
        if &bytes[12..16] == b"VP8X" {
            let w = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]) + 1;
            let h = u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]) + 1;
            return Some((w, h));
        }
        return None;
    }
    if bytes.len() > 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            if (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 {
                let h = u16::from_be_bytes(bytes[i + 5..i + 7].try_into().ok()?) as u32;
                let w = u16::from_be_bytes(bytes[i + 7..i + 9].try_into().ok()?) as u32;
                return Some((w, h));
            }
            let len = u16::from_be_bytes(bytes[i + 2..i + 4].try_into().ok()?) as usize;
            i += 2 + len;
        }
    }
    None
}

/// Identifiant SEQ Word d'une étiquette de légende (M4.7) : sans
/// espace ni accent (« Schéma » -> « Schema »), comme Word l'exige.
fn seq_identifier(label: &str) -> String {
    let mut out = String::new();
    for ch in label.chars() {
        let folded = match ch {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'è' | 'ê' | 'ë' | 'é' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ÿ' => 'y',
            'À' | 'Â' | 'Ä' | 'Á' => 'A',
            'È' | 'Ê' | 'Ë' | 'É' => 'E',
            'Î' | 'Ï' | 'Í' => 'I',
            'Ô' | 'Ö' | 'Ó' => 'O',
            'Ù' | 'Û' | 'Ü' | 'Ú' => 'U',
            'Ç' => 'C',
            other => other,
        };
        if folded.is_ascii_alphanumeric() {
            out.push(folded);
        }
    }
    if out.is_empty() {
        "Caption".into()
    } else {
        out
    }
}

fn twips(mm: f64) -> i64 {
    (mm * 1440.0 / 25.4).round() as i64
}

fn half_points(pt: f64) -> i64 {
    (pt * 2.0).round() as i64
}

fn hex(color: &str) -> String {
    color.trim_start_matches('#').to_ascii_uppercase()
}

fn esc_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn esc_attr(s: &str) -> String {
    esc_text(s).replace('"', "&quot;")
}

// ---------------------------------------------------------------- zip (stored)

fn zip_stored(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in parts {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0x21u16.to_le_bytes()); // date 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x21u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0u8; 8]); // extra, comment, disk, internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
