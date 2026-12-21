//! Modèle documentaire sémantique pagette/0.1 (spec §6).
use serde::{Deserialize, Serialize};

pub const SCHEMA_ID: &str = "pagette/0.1";
/// Schéma du prototype Python, accepté en lecture pour la parité des exemples.
pub const LEGACY_SCHEMA_ID: &str = "docengine/0.1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Document {
    pub schema: String,
    pub id: String,
    #[serde(default)]
    pub version: u64,
    pub metadata: Metadata,
    #[serde(default)]
    pub page: Page,
    #[serde(default = "default_theme")]
    pub theme: ThemeSpec,
    /// Déclarations de variables typées (M4.8) : type, défaut, format,
    /// locale, contraintes. Le publipostage et les champs `variable`
    /// s'y réfèrent ; un placeholder non déclaré est inféré en texte.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<VariableDef>,
    /// Valeurs courantes des variables (M4.8), typées selon les
    /// déclarations. Un enregistrement de publipostage les remplace.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub values: std::collections::BTreeMap<String, serde_json::Value>,
    pub sections: Vec<Section>,
}

fn default_theme() -> ThemeSpec {
    ThemeSpec::Named("rapport".into())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Metadata {
    pub title: String,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
}

fn default_lang() -> String {
    "fr".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    #[serde(default = "default_size")]
    pub size: String,
    #[serde(default)]
    pub landscape: bool,
    #[serde(default)]
    pub margins_mm: Margins,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            size: default_size(),
            landscape: false,
            margins_mm: Margins::default(),
        }
    }
}

fn default_size() -> String {
    "A4".into()
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Margins {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl Default for Margins {
    fn default() -> Self {
        Self {
            top: 20.0,
            right: 18.0,
            bottom: 20.0,
            left: 18.0,
        }
    }
}

impl Page {
    /// Dimensions (largeur, hauteur) en mm, orientation appliquée.
    pub fn dims_mm(&self) -> (f64, f64) {
        let (w, h) = match self.size.as_str() {
            "A5" => (148.0, 210.0),
            "Letter" => (215.9, 279.4),
            _ => (210.0, 297.0),
        };
        if self.landscape {
            (h, w)
        } else {
            (w, h)
        }
    }
    pub fn text_width_mm(&self) -> f64 {
        self.dims_mm().0 - self.margins_mm.left - self.margins_mm.right
    }
    pub fn text_height_mm(&self) -> f64 {
        self.dims_mm().1 - self.margins_mm.top - self.margins_mm.bottom
    }
}

/// Thème : nom d'un thème fourni, ou jetons explicites (surcharges partielles
/// appliquées sur le thème `rapport`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ThemeSpec {
    Named(String),
    Tokens(Box<ThemeTokens>),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ThemeTokens {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_pt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h1_pt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h2_pt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h3_pt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h4_pt: Option<f64>,
}

/// Jetons résolus, prêts pour le backend.
#[derive(Clone, Debug)]
pub struct Theme {
    pub name: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub surface: String,
    pub font: String,
    pub body_pt: f64,
    pub h1_pt: f64,
    pub h2_pt: f64,
    pub h3_pt: f64,
    pub h4_pt: f64,
}

pub fn builtin_theme(name: &str) -> Option<Theme> {
    let t = |name: &str,
             text: &str,
             muted: &str,
             accent: &str,
             surface: &str,
             body: f64,
             h1: f64,
             h2: f64,
             h3: f64| Theme {
        name: name.into(),
        text: text.into(),
        muted: muted.into(),
        accent: accent.into(),
        surface: surface.into(),
        font: "Libertinus Serif".into(),
        body_pt: body,
        h1_pt: h1,
        h2_pt: h2,
        h3_pt: h3,
        h4_pt: h3 - 1.0,
    };
    match name {
        "rapport" => Some(t(
            "rapport", "#1c2430", "#5b6779", "#1a4d99", "#eef3fa", 11.0, 20.0, 15.0, 12.5,
        )),
        "lettre" => Some(t(
            "lettre", "#222222", "#666666", "#333333", "#f4f4f4", 11.5, 16.0, 13.0, 12.0,
        )),
        "cours" => Some(t(
            "cours", "#1e2a22", "#5f7263", "#17603a", "#edf5ef", 11.0, 19.0, 15.0, 12.5,
        )),
        _ => None,
    }
}

pub const THEME_NAMES: [&str; 3] = ["cours", "lettre", "rapport"];

impl ThemeSpec {
    pub fn resolve(&self) -> Theme {
        match self {
            ThemeSpec::Named(name) => {
                builtin_theme(name).unwrap_or_else(|| builtin_theme("rapport").unwrap())
            }
            ThemeSpec::Tokens(tok) => {
                let base_name = tok.name.as_deref().unwrap_or("rapport");
                let mut theme =
                    builtin_theme(base_name).unwrap_or_else(|| builtin_theme("rapport").unwrap());
                if let Some(v) = &tok.text {
                    theme.text = v.clone();
                }
                if let Some(v) = &tok.muted {
                    theme.muted = v.clone();
                }
                if let Some(v) = &tok.accent {
                    theme.accent = v.clone();
                }
                if let Some(v) = &tok.surface {
                    theme.surface = v.clone();
                }
                if let Some(v) = &tok.font {
                    theme.font = v.clone();
                }
                if let Some(v) = tok.body_pt {
                    theme.body_pt = v;
                }
                if let Some(v) = tok.h1_pt {
                    theme.h1_pt = v;
                }
                if let Some(v) = tok.h2_pt {
                    theme.h2_pt = v;
                }
                if let Some(v) = tok.h3_pt {
                    theme.h3_pt = v;
                }
                if let Some(v) = tok.h4_pt {
                    theme.h4_pt = v;
                }
                theme
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Section {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<HeaderFooter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<HeaderFooter>,
    /// Colonnes de page pour la section (1 à 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u8>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HeaderFooter {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    /// Condition d'affichage (M4.8) : le bloc n'est rendu que si la
    /// condition sur une variable est vraie. Condition non résolue =
    /// bloc conservé + diagnostic VARIABLE_UNRESOLVED (jamais de
    /// disparition silencieuse).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<Condition>,
    #[serde(flatten)]
    pub kind: BlockKind,
}

/// Condition sur une variable (M4.8), bloc conditionnel et champ `if`.
/// `operator` : eq, ne, gt, gte, lt, lte, contains, truthy, falsy,
/// empty, not_empty. `value` est comparée dans le type déclaré.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Condition {
    pub variable: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

impl Condition {
    pub fn operator(&self) -> &str {
        self.operator.as_deref().unwrap_or("truthy")
    }
}

pub const CONDITION_OPERATORS: [&str; 11] = [
    "eq",
    "ne",
    "gt",
    "gte",
    "lt",
    "lte",
    "contains",
    "truthy",
    "falsy",
    "empty",
    "not_empty",
];

/// Déclaration d'une variable de document / publipostage (M4.8).
/// `type` : text, number, integer, boolean, date, time, datetime,
/// currency. `format` dépend du type (date : iso/short/medium/long ;
/// nombre : decimal/percent ; monnaie : currency ; booléen : labels) ;
/// `locale` explicite (fr-FR, fr-BJ, en-US, en-GB, de-DE, es-ES),
/// défaut : langue du document ramenée à une locale connue, sinon fr-FR.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VariableDef {
    pub name: String,
    #[serde(default = "default_variable_type", rename = "type")]
    pub kind: String,
    /// Requise : absente sans défaut = erreur localisée. Absente et non
    /// requise = rendue vide. Défaut : false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    /// Code monnaie ISO (type currency) : XOF, EUR, USD, GBP, CHF…
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// Décimales fixes (number/currency/integer), 0 à 6.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// Bornes numériques (number/integer/currency).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// Longueurs de texte (type text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    /// Valeurs admises (type text).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// Expression calculée (M4.8) sur d'autres variables numériques :
    /// `quantite * prix`, parenthèses, `round(x, n)`, `min`, `max`,
    /// `abs`. Une variable calculée n'accepte pas de valeur fournie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub true_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub false_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

fn default_variable_type() -> String {
    "text".into()
}

pub const VARIABLE_TYPES: [&str; 8] = [
    "text", "number", "integer", "boolean", "date", "time", "datetime", "currency",
];
pub const FIELD_LOCALES: [&str; 6] = ["fr-FR", "fr-BJ", "en-US", "en-GB", "de-DE", "es-ES"];
pub const CURRENCIES: [&str; 8] = ["XOF", "XAF", "EUR", "USD", "GBP", "CHF", "CAD", "MAD"];

/// Champ insérable dans un run (M4.8), texte généré comme un renvoi.
/// `kind` : page, pages, date, time, datetime, title, author, subject,
/// keywords, variable, merge_field, if. `name` pour variable /
/// merge_field ; `condition` + `then`/`else` pour if ; `value` est
/// l'instantané résolu (date/heure ou texte formaté) posé par la
/// résolution : le PDF le rend, le DOCX émet le champ Word natif avec
/// ce résultat pré-rempli.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Field {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<Box<Condition>>,
    #[serde(default, rename = "then", skip_serializing_if = "Option::is_none")]
    pub then_text: Option<String>,
    #[serde(default, rename = "else", skip_serializing_if = "Option::is_none")]
    pub else_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Opérande gauche résolu d'un champ `if` (instruction IF Word).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operand: Option<String>,
}

pub const FIELD_KINDS: [&str; 12] = [
    "page",
    "pages",
    "date",
    "time",
    "datetime",
    "title",
    "author",
    "subject",
    "keywords",
    "variable",
    "merge_field",
    "if",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockKind {
    Heading {
        level: u8,
        #[serde(default)]
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        runs: Vec<Run>,
        /// Maintenir le titre avec le bloc suivant (défaut : oui).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep_with_next: Option<bool>,
        /// Autoriser la coupure des mots très longs (correction TEXT_OVERFLOW).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow_breaks: Option<bool>,
    },
    Paragraph {
        runs: Vec<Run>,
        /// left | center | right | justify (défaut : justify, M4.5).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<String>,
        /// Interligne multiple façon Word (1 = simple, 1.5, 2…), M4.5.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line_spacing: Option<f64>,
        /// Espace avant le paragraphe, en points (remplace l'espacement
        /// par défaut du thème quand il est présent), M4.5.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space_before_pt: Option<f64>,
        /// Espace après le paragraphe, en points, M4.5.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space_after_pt: Option<f64>,
        /// Retrait gauche en mm (négatif = retrait dans la marge), M4.5.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        indent_left_mm: Option<f64>,
        /// Retrait droit en mm (négatif = retrait dans la marge), M4.5.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        indent_right_mm: Option<f64>,
        /// Retrait de première ligne en mm (>= 0), M4.5.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_line_indent_mm: Option<f64>,
        /// Retrait suspendu en mm (>= 0) : première ligne en saillie,
        /// lignes suivantes retirées. Exclusif avec le retrait de
        /// première ligne, M4.5.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hanging_indent_mm: Option<f64>,
        /// Taquets de tabulation (positions en mm depuis le bord gauche
        /// de la zone de texte, comme Word). Sans taquet, `\t` saute au
        /// prochain multiple de 12,7 mm, M4.5.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tab_stops: Vec<TabStop>,
        /// Contrôle veuves/orphelines (défaut : oui).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        widow_orphan_control: Option<bool>,
        /// Garder le paragraphe entier sur une page si possible.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep_together: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow_breaks: Option<bool>,
    },
    List {
        #[serde(default)]
        ordered: bool,
        /// Format de numérotation appliqué à tous les niveaux (M4.6) :
        /// decimal, decimal_paren, lower_alpha, lower_alpha_paren,
        /// upper_alpha, upper_alpha_paren, lower_roman,
        /// lower_roman_paren, upper_roman, upper_roman_paren.
        /// Sa présence implique une liste numérotée.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        numbering: Option<String>,
        /// Formats par niveau (1 à 3, mêmes valeurs que `numbering`),
        /// exclusif avec `numbering` (M4.6). Le dernier format se
        /// répète aux niveaux plus profonds.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        levels: Vec<String>,
        /// Numérotation complète multi-niveaux (« 1.2. », « 1.a) »),
        /// M4.6.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        multilevel: Option<bool>,
        /// Numéro de départ du premier niveau (M4.6, défaut 1).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<u32>,
        /// Reprendre la numérotation de la liste numérotée précédente
        /// (M4.6) ; le format est hérité s'il n'est pas redéclaré à
        /// l'identique. Exclusif avec `start` et `continue_from`.
        #[serde(default, rename = "continue", skip_serializing_if = "Option::is_none")]
        continue_numbering: Option<bool>,
        /// Reprendre la numérotation de la liste numérotée portant cet
        /// identifiant (M4.6). Exclusif avec `start`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        continue_from: Option<String>,
        /// Liste à cocher (M4.6) : chaque item porte `checked`.
        /// Exclusive avec la numérotation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checklist: Option<bool>,
        items: Vec<ListItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow_breaks: Option<bool>,
    },
    Table {
        columns: Vec<TableColumn>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        header: Vec<Cell>,
        #[serde(default)]
        rows: Vec<Vec<Cell>>,
        #[serde(default = "default_true")]
        repeat_header: bool,
        /// Autoriser la coupure d'une ligne entre pages (défaut Typst).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row_breakable: Option<bool>,
        /// Style prédéfini (M4.6) : grid (défaut historique), banded,
        /// minimal, plain.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<String>,
        /// Ligne de titre mise en valeur (M4.6) ; défaut selon le style
        /// (grid/banded : oui, minimal/plain : gras seul si oui).
        /// Sans effet sans `header`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        header_row: Option<bool>,
        /// Zébrage des lignes de données (M4.6) ; défaut selon le style
        /// (banded : oui, autres : non).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        banded_rows: Option<bool>,
        /// Ligne de total : dernière ligne de données en gras, filet
        /// supérieur renforcé (M4.6, défaut non).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total_row: Option<bool>,
        /// Alignement vertical par défaut des cellules (M4.6) :
        /// top (défaut), center, bottom. La colonne puis la cellule
        /// peuvent le surcharger.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vertical_align: Option<String>,
        /// Bordures du tableau (M4.6) : un objet bordure appliqué à
        /// tous les côtés, ou un objet par côté (top, right, bottom,
        /// left, inside_h, inside_v). Surcharge le style.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        borders: Option<BordersSpec>,
        /// Légende du tableau (M4.7), au-dessus par défaut.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
        /// Légende numérotée « Tableau 1 » (M4.7) ; impliquée par
        /// `caption_label`. Absent = légende libre historique.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption_numbered: Option<bool>,
        /// Étiquette de légende personnalisée (M4.7), ex. « Schéma » :
        /// compteur propre, comme le SEQ Word.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption_label: Option<String>,
        /// Position de la légende (M4.7) : above (défaut tableau) ou below.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption_position: Option<String>,
    },
    Image {
        src: String,
        alt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
        /// Légende numérotée « Figure 1 » (M4.7) ; impliquée par
        /// `caption_label`. Absent = rendu historique, `false` =
        /// légende libre sans préfixe.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption_numbered: Option<bool>,
        /// Étiquette de légende personnalisée (M4.7) : compteur propre.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption_label: Option<String>,
        /// Position de la légende (M4.7) : below (défaut figure) ou above.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption_position: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width_mm: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height_mm: Option<f64>,
    },
    Callout {
        #[serde(default = "default_callout_kind")]
        kind: String,
        #[serde(default)]
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        runs: Vec<Run>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow_breaks: Option<bool>,
    },
    Columns {
        count: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gutter_mm: Option<f64>,
        blocks: Vec<Block>,
    },
    Toc {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        depth: Option<u8>,
        /// Instantané d'entrées fourni par l'auteur ; absent = sommaire
        /// automatique toujours frais. Présent et divergent = TOC_STALE.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entries: Option<Vec<TocEntry>>,
    },
    /// Table des figures ou des tableaux (M4.7) : entrées générées
    /// depuis les légendes numérotées, numéros de page du rendu.
    /// `entries` = instantané optionnel, divergent = TOC_STALE.
    CaptionList {
        /// figures (défaut) ou tables.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entries: Option<Vec<TocEntry>>,
    },
    /// Emplacement des notes de fin (M4.7). Absent : les notes de fin
    /// sont ajoutées en fin de document (PDF) ; en DOCX, Word les place
    /// nativement en fin de document (endnotes.xml).
    Endnotes {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    PageBreak,
    ColumnBreak,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TocEntry {
    pub block: String,
    pub title: String,
    pub page: usize,
}

fn default_true() -> bool {
    true
}
fn default_callout_kind() -> String {
    "note".into()
}

impl BlockKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            BlockKind::Heading { .. } => "heading",
            BlockKind::Paragraph { .. } => "paragraph",
            BlockKind::List { .. } => "list",
            BlockKind::Table { .. } => "table",
            BlockKind::Image { .. } => "image",
            BlockKind::Callout { .. } => "callout",
            BlockKind::Columns { .. } => "columns",
            BlockKind::Toc { .. } => "toc",
            BlockKind::CaptionList { .. } => "caption_list",
            BlockKind::Endnotes { .. } => "endnotes",
            BlockKind::PageBreak => "page_break",
            BlockKind::ColumnBreak => "column_break",
        }
    }
}

/// Taquet de tabulation d'un paragraphe (M4.5).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TabStop {
    /// Position en mm depuis le bord gauche de la zone de texte
    /// (convention Word `w:pos`, retraits non compris).
    pub position_mm: f64,
    /// left | center | right | decimal (défaut : left).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    /// Points de conduite : none | dot | hyphen | underscore
    /// (défaut : none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader: Option<String>,
}

impl TabStop {
    pub fn align(&self) -> &str {
        self.align.as_deref().unwrap_or("left")
    }
    pub fn leader(&self) -> &str {
        self.leader.as_deref().unwrap_or("none")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub code: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, rename = "sup", skip_serializing_if = "is_false")]
    pub superscript: bool,
    #[serde(default, rename = "sub", skip_serializing_if = "is_false")]
    pub subscript: bool,
    /// Souligné simple (M4.5).
    #[serde(default, skip_serializing_if = "is_false")]
    pub underline: bool,
    /// Barré simple (M4.5).
    #[serde(default, skip_serializing_if = "is_false")]
    pub strikethrough: bool,
    /// Petites capitales (M4.5).
    #[serde(default, skip_serializing_if = "is_false")]
    pub small_caps: bool,
    /// Couleur du texte « #rrggbb » (M4.5) ; auditée par
    /// CONTRAST_TOO_LOW contre le fond effectif.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Surlignage « #rrggbb » (M4.5), couleur libre (DOCX : ombrage
    /// `w:shd`, pas le `w:highlight` limité aux couleurs nommées).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    /// Taille du corps en points (M4.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_pt: Option<f64>,
    /// Famille de police (M4.5) ; absente des polices embarquées =
    /// FONT_MISSING localisé au bloc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Note de bas de page ancrée après le texte du run (M4.7) ;
    /// numérotation automatique continue, bas de page réel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footnote: Option<Box<Note>>,
    /// Note de fin ancrée après le texte du run (M4.7) ; marqueur en
    /// chiffres romains minuscules, notes regroupées en fin de document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endnote: Option<Box<Note>>,
    /// Renvoi croisé généré (M4.7) : le texte du run doit être vide,
    /// le contenu (« Figure 3 », page…) est résolu au rendu. Exclusif
    /// avec `link`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_ref: Option<CrossRef>,
    /// Champ généré (M4.8) : page, date, titre, variable… Le texte du
    /// run doit être vide ; exclusif avec `link` et `cross_ref`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<Field>,
}

/// Contenu d'une note de bas de page ou de fin (M4.7) : texte simple
/// ou runs formatés (sans lien, renvoi ni note imbriquée).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Note {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<Run>,
}

impl Note {
    pub fn runs(&self) -> Vec<Run> {
        if self.runs.is_empty() {
            vec![Run::plain(self.text.clone())]
        } else {
            self.runs.clone()
        }
    }
    pub fn plain_text(&self) -> String {
        self.runs().iter().map(|r| r.text.as_str()).collect()
    }
}

/// Renvoi croisé (M4.7) vers l'identifiant stable d'un bloc.
/// `kind` : label (« Figure 3 », défaut), text (texte de légende ou de
/// titre), page (numéro seul), label_page (« Figure 3, page 5 »).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CrossRef {
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

impl CrossRef {
    pub fn kind(&self) -> &str {
        self.kind.as_deref().unwrap_or("label")
    }
}

pub const CROSS_REF_KINDS: [&str; 4] = ["label", "text", "page", "label_page"];

fn is_false(b: &bool) -> bool {
    !*b
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ListItem {
    Text(String),
    Rich {
        #[serde(default)]
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        runs: Vec<Run>,
        /// Case cochée (M4.6, liste `checklist` seulement ; défaut non).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checked: Option<bool>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        items: Vec<ListItem>,
    },
}

impl ListItem {
    pub fn checked(&self) -> bool {
        match self {
            ListItem::Text(_) => false,
            ListItem::Rich { checked, .. } => *checked == Some(true),
        }
    }
    pub fn runs(&self) -> Vec<Run> {
        match self {
            ListItem::Text(t) => vec![Run::plain(t.clone())],
            ListItem::Rich { text, runs, .. } => {
                if runs.is_empty() {
                    vec![Run::plain(text.clone())]
                } else {
                    runs.clone()
                }
            }
        }
    }
    pub fn children(&self) -> &[ListItem] {
        match self {
            ListItem::Text(_) => &[],
            ListItem::Rich { items, .. } => items,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TableColumn {
    /// « 32mm », « 3cm », « 90pt », « 1fr », « auto ».
    pub width: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    /// Alignement vertical des cellules de la colonne (M4.6) :
    /// top, center, bottom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_align: Option<String>,
    /// Fond des cellules de la colonne « #rrggbb » (M4.6) ; la ligne
    /// de titre et le fond de cellule priment, il prime sur le zébrage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
}

/// Une bordure (M4.6) : style single, dashed, dotted ou none ;
/// épaisseur en points (défaut 0,7) et couleur « #rrggbb »
/// (défaut : accent du thème).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Border {
    pub style: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_pt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Bordures par côté (M4.6). `inside_h`/`inside_v` ne concernent que
/// les bordures de tableau ; une cellule n'utilise que ses quatre côtés.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BorderSides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<Border>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<Border>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<Border>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<Border>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside_h: Option<Border>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside_v: Option<Border>,
}

/// Bordures déclarées (M4.6) : soit une bordure unique pour tous les
/// côtés (objet avec `style`), soit un objet par côté.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BordersSpec {
    All(Border),
    Sides(Box<BorderSides>),
}

/// Bordure résolue, prête pour les backends (M4.6).
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedBorder {
    /// single | dashed | dotted | none
    pub style: String,
    pub width_pt: f64,
    pub color: String,
}

impl Border {
    pub fn resolve(&self, theme: &Theme) -> ResolvedBorder {
        ResolvedBorder {
            style: self.style.clone(),
            width_pt: self.width_pt.unwrap_or(0.7),
            color: self.color.clone().unwrap_or_else(|| theme.accent.clone()),
        }
    }
}

impl BordersSpec {
    /// Bordure déclarée pour un côté nommé, si le spec la couvre.
    pub fn side(&self, name: &str) -> Option<&Border> {
        match self {
            BordersSpec::All(border) => Some(border),
            BordersSpec::Sides(sides) => match name {
                "top" => sides.top.as_ref(),
                "right" => sides.right.as_ref(),
                "bottom" => sides.bottom.as_ref(),
                "left" => sides.left.as_ref(),
                "inside_h" => sides.inside_h.as_ref(),
                "inside_v" => sides.inside_v.as_ref(),
                _ => None,
            },
        }
    }
}

pub const NUMBERING_FORMATS: [&str; 10] = [
    "decimal",
    "decimal_paren",
    "lower_alpha",
    "lower_alpha_paren",
    "upper_alpha",
    "upper_alpha_paren",
    "lower_roman",
    "lower_roman_paren",
    "upper_roman",
    "upper_roman_paren",
];

pub const TABLE_STYLES: [&str; 4] = ["grid", "banded", "minimal", "plain"];
pub const BORDER_STYLES: [&str; 4] = ["single", "dashed", "dotted", "none"];
pub const VERTICAL_ALIGNS: [&str; 3] = ["top", "center", "bottom"];

/// Décompose un format de numérotation en (base, suffixe) : la base est
/// le nom OOXML (`decimal`, `lowerLetter`…), le suffixe « . » ou « ) ».
pub fn numbering_parts(format: &str) -> (&'static str, &'static str) {
    match format {
        "decimal_paren" => ("decimal", ")"),
        "lower_alpha" => ("lowerLetter", "."),
        "lower_alpha_paren" => ("lowerLetter", ")"),
        "upper_alpha" => ("upperLetter", "."),
        "upper_alpha_paren" => ("upperLetter", ")"),
        "lower_roman" => ("lowerRoman", "."),
        "lower_roman_paren" => ("lowerRoman", ")"),
        "upper_roman" => ("upperRoman", "."),
        "upper_roman_paren" => ("upperRoman", ")"),
        _ => ("decimal", "."),
    }
}

/// Symbole Typst d'un format de numérotation (1, a, A, i, I).
pub fn numbering_typst_symbol(format: &str) -> &'static str {
    match numbering_parts(format).0 {
        "lowerLetter" => "a",
        "upperLetter" => "A",
        "lowerRoman" => "i",
        "upperRoman" => "I",
        _ => "1",
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Cell {
    Text(String),
    Rich {
        #[serde(default)]
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        runs: Vec<Run>,
        /// Contenu riche en blocs (M4.6) : paragraphes, listes, images,
        /// tableaux et encadrés imbriqués. Exclusif avec `text`/`runs`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blocks: Vec<Block>,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        colspan: u32,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        rowspan: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<String>,
        /// Alignement vertical de la cellule (M4.6) :
        /// top, center, bottom.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vertical_align: Option<String>,
        /// Fond de cellule « #rrggbb » (M4.6) ; prime sur le style, le
        /// zébrage et le fond de colonne. Le contraste du texte sur ce
        /// fond est audité (CONTRAST_TOO_LOW).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        background: Option<String>,
        /// Bordures de la cellule (M4.6), par côté ou uniformes ;
        /// priment sur les bordures du tableau et du style.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        borders: Option<BordersSpec>,
    },
}

fn one() -> u32 {
    1
}
fn is_one(v: &u32) -> bool {
    *v == 1
}

impl Cell {
    pub fn runs(&self) -> Vec<Run> {
        match self {
            Cell::Text(t) => vec![Run::plain(t.clone())],
            Cell::Rich {
                text, runs, blocks, ..
            } => {
                if !runs.is_empty() {
                    runs.clone()
                } else if !blocks.is_empty() {
                    // Contenu en blocs (M4.6) : pas de runs directs.
                    Vec::new()
                } else {
                    vec![Run::plain(text.clone())]
                }
            }
        }
    }
    pub fn blocks(&self) -> &[Block] {
        match self {
            Cell::Text(_) => &[],
            Cell::Rich { blocks, .. } => blocks,
        }
    }
    pub fn vertical_align(&self) -> Option<&str> {
        match self {
            Cell::Text(_) => None,
            Cell::Rich { vertical_align, .. } => vertical_align.as_deref(),
        }
    }
    pub fn background(&self) -> Option<&str> {
        match self {
            Cell::Text(_) => None,
            Cell::Rich { background, .. } => background.as_deref(),
        }
    }
    pub fn borders(&self) -> Option<&BordersSpec> {
        match self {
            Cell::Text(_) => None,
            Cell::Rich { borders, .. } => borders.as_ref(),
        }
    }
    pub fn colspan(&self) -> u32 {
        match self {
            Cell::Text(_) => 1,
            Cell::Rich { colspan, .. } => *colspan,
        }
    }
    pub fn rowspan(&self) -> u32 {
        match self {
            Cell::Text(_) => 1,
            Cell::Rich { rowspan, .. } => *rowspan,
        }
    }
    pub fn align(&self) -> Option<&str> {
        match self {
            Cell::Text(_) => None,
            Cell::Rich { align, .. } => align.as_deref(),
        }
    }
}

impl Block {
    /// Blocs enfants directs, dans l'ordre du document : blocs d'un
    /// `columns`, blocs des cellules d'un tableau (en-tête puis lignes,
    /// M4.6).
    pub fn child_blocks(&self) -> Vec<&Block> {
        match &self.kind {
            BlockKind::Columns { blocks, .. } => blocks.iter().collect(),
            BlockKind::Table { header, rows, .. } => header
                .iter()
                .chain(rows.iter().flatten())
                .flat_map(|cell| cell.blocks().iter())
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl Document {
    /// Tous les blocs, y compris ceux imbriqués dans `columns` et dans
    /// les cellules de tableau (M4.6), dans l'ordre du document.
    pub fn iter_blocks(&self) -> Vec<&Block> {
        fn walk<'a>(blocks: &[&'a Block], out: &mut Vec<&'a Block>) {
            for b in blocks {
                out.push(b);
                walk(&b.child_blocks(), out);
            }
        }
        let mut out = Vec::new();
        for s in &self.sections {
            walk(&s.blocks.iter().collect::<Vec<_>>(), &mut out);
        }
        out
    }

    pub fn block(&self, id: &str) -> Option<&Block> {
        self.iter_blocks().into_iter().find(|b| b.id == id)
    }

    /// Parent `columns` direct de chaque bloc imbriqué (id enfant -> id parent).
    /// Enfant → (bloc colonnes parent, nombre, gouttière mm).
    pub fn columns_parents(&self) -> std::collections::HashMap<String, (String, u8, f64)> {
        fn walk(blocks: &[&Block], out: &mut std::collections::HashMap<String, (String, u8, f64)>) {
            for block in blocks {
                if let BlockKind::Columns {
                    count: columns,
                    gutter_mm,
                    blocks: inner,
                } = &block.kind
                {
                    for child in inner {
                        out.insert(
                            child.id.clone(),
                            (block.id.clone(), *columns, gutter_mm.unwrap_or(8.0)),
                        );
                    }
                }
                walk(&block.child_blocks(), out);
            }
        }
        let mut out = std::collections::HashMap::new();
        for section in &self.sections {
            walk(&section.blocks.iter().collect::<Vec<_>>(), &mut out);
        }
        out
    }

    pub fn block_parents(&self) -> std::collections::HashMap<String, String> {
        fn walk(
            blocks: &[&Block],
            parent: Option<&str>,
            out: &mut std::collections::HashMap<String, String>,
        ) {
            for b in blocks {
                if let Some(p) = parent {
                    out.insert(b.id.clone(), p.to_string());
                }
                walk(&b.child_blocks(), Some(&b.id), out);
            }
        }
        let mut out = std::collections::HashMap::new();
        for s in &self.sections {
            walk(&s.blocks.iter().collect::<Vec<_>>(), None, &mut out);
        }
        out
    }
}

impl Block {
    /// Texte brut du bloc (titres, runs, items, cellules, légende).
    pub fn plain_text(&self) -> String {
        fn runs_text(runs: &[Run], out: &mut String) {
            for r in runs {
                out.push_str(&r.text);
                if let Some(field) = &r.field {
                    if let Some(value) = &field.value {
                        out.push_str(value);
                    }
                }
                // Le texte des notes compte pour les glyphes (M4.7).
                for note in [&r.footnote, &r.endnote].into_iter().flatten() {
                    out.push_str(&note.plain_text());
                }
            }
        }
        fn items_text(items: &[ListItem], out: &mut String) {
            for item in items {
                runs_text(&item.runs(), out);
                items_text(item.children(), out);
            }
        }
        let mut out = String::new();
        match &self.kind {
            BlockKind::Heading { text, runs, .. } | BlockKind::Callout { text, runs, .. } => {
                if runs.is_empty() {
                    out.push_str(text);
                } else {
                    runs_text(runs, &mut out);
                }
            }
            BlockKind::Paragraph { runs, .. } => runs_text(runs, &mut out),
            BlockKind::List { items, .. } => items_text(items, &mut out),
            BlockKind::Table {
                header,
                rows,
                caption,
                ..
            } => {
                if let Some(caption) = caption {
                    out.push_str(caption);
                }
                for cell in header.iter().chain(rows.iter().flatten()) {
                    runs_text(&cell.runs(), &mut out);
                }
            }
            BlockKind::Image {
                caption: Some(caption),
                ..
            } => out.push_str(caption),
            BlockKind::Toc { title, .. } => {
                out.push_str(title.as_deref().unwrap_or("Sommaire"));
            }
            BlockKind::CaptionList { kind, title, .. } => {
                out.push_str(
                    title
                        .as_deref()
                        .unwrap_or(if kind.as_deref() == Some("tables") {
                            "Table des tableaux"
                        } else {
                            "Table des figures"
                        }),
                );
            }
            BlockKind::Endnotes { title } => {
                out.push_str(title.as_deref().unwrap_or("Notes de fin"));
            }
            _ => {}
        }
        out
    }
}

/// Largeur fixe en mm d'une colonne (« 32mm », « 3cm », « 90pt »).
/// `None` pour « 1fr » / « auto ».
pub fn parse_width_mm(width: &str) -> Option<f64> {
    let w = width.trim();
    for (suffix, factor) in [("mm", 1.0), ("cm", 10.0), ("pt", 25.4 / 72.0)] {
        if let Some(num) = w.strip_suffix(suffix) {
            return num.trim().parse::<f64>().ok().map(|v| v * factor);
        }
    }
    None
}

pub fn is_valid_width(width: &str) -> bool {
    let w = width.trim();
    if w == "auto" {
        return true;
    }
    if let Some(num) = w.strip_suffix("fr") {
        return num.trim().parse::<f64>().map(|v| v > 0.0).unwrap_or(false);
    }
    parse_width_mm(w).map(|v| v > 0.0).unwrap_or(false)
}

pub fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Format français d'une mesure : « 26,1 ».
pub fn fmt_mm_fr(v: f64) -> String {
    format!("{:.1}", round1(v)).replace('.', ",")
}

// ------------------------------------------------------------------ M4.6
// Listes et tableaux pro : résolutions partagées par le backend Typst,
// l'export DOCX et l'audit, pour que les trois voient exactement la même
// numérotation, les mêmes fonds/bordures et les mêmes largeurs utiles.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Checklist,
    Ordered,
}

/// Liste résolue (M4.6) : format par niveau, départ effectif et reprise.
#[derive(Clone, Debug)]
pub struct ResolvedList {
    pub kind: ListKind,
    /// Format de chaque niveau (toujours 3 entrées).
    pub levels: Vec<String>,
    pub multilevel: bool,
    /// Numéro effectif du premier item du niveau 1.
    pub start: u32,
    /// Liste dont la numérotation est reprise, le cas échéant.
    pub continue_of: Option<String>,
    /// Un champ M4.6 est présent : génération « pro » (enum Typst,
    /// abstractNum dédié) plutôt que le chemin historique.
    pub pro: bool,
}

impl Document {
    /// Résout chaque liste du document, dans l'ordre du document
    /// (cellules de tableau comprises) : formats hérités en reprise,
    /// départ effectif après reprise en chaîne.
    pub fn resolved_lists(&self) -> std::collections::HashMap<String, ResolvedList> {
        let mut out: std::collections::HashMap<String, ResolvedList> = Default::default();
        // Dernière liste numérotée vue : (id, items de niveau 1).
        let mut last_ordered: Option<String> = None;
        let mut top_counts: std::collections::HashMap<String, u32> = Default::default();
        for block in self.iter_blocks() {
            let BlockKind::List {
                ordered,
                numbering,
                levels,
                multilevel,
                start,
                continue_numbering,
                continue_from,
                checklist,
                items,
                ..
            } = &block.kind
            else {
                continue;
            };
            let pro = numbering.is_some()
                || !levels.is_empty()
                || multilevel.is_some()
                || start.is_some()
                || continue_numbering.is_some()
                || continue_from.is_some()
                || checklist.is_some();
            let kind = if *checklist == Some(true) {
                ListKind::Checklist
            } else if *ordered
                || numbering.is_some()
                || !levels.is_empty()
                || start.is_some()
                || continue_numbering == &Some(true)
                || continue_from.is_some()
            {
                ListKind::Ordered
            } else {
                ListKind::Bullet
            };
            let target_id = if kind == ListKind::Ordered {
                continue_from.clone().or_else(|| {
                    if *continue_numbering == Some(true) {
                        last_ordered.clone()
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            let target = target_id
                .as_ref()
                .and_then(|id| out.get(id))
                .filter(|spec| spec.kind == ListKind::Ordered);
            let mut resolved_levels: Vec<String> = if !levels.is_empty() {
                levels.clone()
            } else if let Some(format) = numbering {
                vec![format.clone()]
            } else if let Some(spec) = target {
                spec.levels.clone()
            } else {
                vec!["decimal".to_string()]
            };
            while resolved_levels.len() < 3 {
                let last = resolved_levels
                    .last()
                    .cloned()
                    .unwrap_or_else(|| "decimal".into());
                resolved_levels.push(last);
            }
            resolved_levels.truncate(3);
            let resolved_multilevel = multilevel
                .or_else(|| target.map(|spec| spec.multilevel))
                .unwrap_or(false);
            let (effective_start, continue_of) = match (target, &target_id) {
                (Some(spec), Some(id)) => (
                    spec.start + top_counts.get(id).copied().unwrap_or(0),
                    Some(id.clone()),
                ),
                _ => (start.unwrap_or(1).max(1), None),
            };
            if kind == ListKind::Ordered {
                last_ordered = Some(block.id.clone());
                top_counts.insert(block.id.clone(), items.len() as u32);
            }
            out.insert(
                block.id.clone(),
                ResolvedList {
                    kind,
                    levels: resolved_levels,
                    multilevel: resolved_multilevel,
                    start: effective_start,
                    continue_of,
                    pro,
                },
            );
        }
        out
    }
}

/// Largeurs de colonnes résolues en mm : fixes telles quelles, `fr`/`auto`
/// se partagent la largeur restante au prorata. Sans part flexible, le
/// tableau garde sa largeur déclarée (comme Typst).
pub fn resolve_column_widths_mm(columns: &[TableColumn], available_mm: f64) -> Vec<f64> {
    let fixed: Vec<Option<f64>> = columns.iter().map(|c| parse_width_mm(&c.width)).collect();
    let fixed_sum: f64 = fixed.iter().flatten().sum();
    let weights: Vec<f64> = columns
        .iter()
        .map(|c| {
            let w = c.width.trim();
            if w == "auto" {
                1.0
            } else if let Some(num) = w.strip_suffix("fr") {
                num.trim().parse::<f64>().unwrap_or(1.0).max(0.0)
            } else {
                0.0
            }
        })
        .collect();
    let weight_sum: f64 = weights.iter().sum();
    let remaining = (available_mm - fixed_sum).max(0.0);
    columns
        .iter()
        .enumerate()
        .map(|(i, _)| match fixed[i] {
            Some(w) => w,
            None => {
                if weight_sum > 0.0 {
                    (remaining * weights[i] / weight_sum).max(3.0)
                } else {
                    3.0
                }
            }
        })
        .collect()
}

/// Position d'une cellule dans la grille, fusions comprises (M4.6) :
/// `row` compte l'en-tête, `data_row` seulement les lignes de données,
/// `col` tient compte des cellules couvertes par un rowspan venu
/// d'au-dessus (le modèle ne les liste pas).
pub struct CellPosition<'a> {
    pub cell: &'a Cell,
    pub is_header: bool,
    pub data_row: Option<usize>,
    pub row: usize,
    pub col: usize,
}

/// Cellules positionnées, groupées par ligne (en-tête d'abord si présent).
pub fn table_cell_positions<'a>(
    columns: &[TableColumn],
    header: &'a [Cell],
    rows: &'a [Vec<Cell>],
) -> Vec<Vec<CellPosition<'a>>> {
    let mut all: Vec<(&[Cell], bool, Option<usize>)> = Vec::new();
    if !header.is_empty() {
        all.push((header, true, None));
    }
    for (i, row) in rows.iter().enumerate() {
        all.push((row, false, Some(i)));
    }
    // Par colonne : lignes restantes couvertes par un rowspan.
    let mut pending: Vec<u32> = vec![0; columns.len()];
    let mut out = Vec::new();
    for (row_index, (cells, is_header, data_row)) in all.into_iter().enumerate() {
        let mut positions = Vec::new();
        let mut next = 0usize;
        let mut col = 0usize;
        while col < columns.len() {
            if pending[col] > 0 {
                pending[col] -= 1;
                col += 1;
                continue;
            }
            let Some(cell) = cells.get(next) else {
                break;
            };
            next += 1;
            let span = (cell.colspan() as usize).min(columns.len() - col).max(1);
            if cell.rowspan() > 1 {
                for slot in pending.iter_mut().skip(col).take(span) {
                    *slot = cell.rowspan() - 1;
                }
            }
            positions.push(CellPosition {
                cell,
                is_header,
                data_row,
                row: row_index,
                col,
            });
            col += span;
        }
        out.push(positions);
    }
    out
}

/// Options de style de tableau résolues (M4.6).
#[derive(Clone, Debug)]
pub struct TableFormat {
    pub style: String,
    pub header_row: bool,
    pub banded_rows: bool,
    pub total_row: bool,
    pub vertical_align: String,
}

impl Block {
    /// Options de style si le bloc est un tableau.
    pub fn table_format(&self) -> Option<TableFormat> {
        let BlockKind::Table {
            style,
            header_row,
            banded_rows,
            total_row,
            vertical_align,
            ..
        } = &self.kind
        else {
            return None;
        };
        let style = style.clone().unwrap_or_else(|| "grid".into());
        Some(TableFormat {
            header_row: header_row.unwrap_or(true),
            banded_rows: banded_rows.unwrap_or(style == "banded"),
            total_row: total_row.unwrap_or(false),
            vertical_align: vertical_align.clone().unwrap_or_else(|| "top".into()),
            style,
        })
    }
}

/// Présentation effective d'une cellule (M4.6), identique en PDF, en
/// DOCX et dans l'audit de contraste.
#[derive(Clone, Debug)]
pub struct CellPresentation {
    pub fill: Option<String>,
    /// Couleur de texte forcée (blanc sur ligne de titre accentuée).
    pub text_color: Option<String>,
    pub bold: bool,
    pub vertical_align: String,
    /// Bordures [haut, droite, bas, gauche].
    pub borders: [ResolvedBorder; 4],
    /// Le fond vient d'un champ explicite (cellule ou colonne) : le
    /// contraste du texte, même sans couleur de run, est audité.
    pub explicit_background: bool,
}

/// Bordures de grille résolues d'un tableau (M4.6) :
/// [top, right, bottom, left, inside_h, inside_v], style prédéfini
/// surchargé par les bordures déclarées du tableau.
pub fn table_borders_resolved(theme: &Theme, table: &Block) -> [ResolvedBorder; 6] {
    let none = ResolvedBorder {
        style: "none".into(),
        width_pt: 0.0,
        color: theme.accent.clone(),
    };
    let single = |width_pt: f64, color: &str| ResolvedBorder {
        style: "single".into(),
        width_pt,
        color: color.to_string(),
    };
    let format = table.table_format();
    let style = format.as_ref().map(|f| f.style.as_str()).unwrap_or("grid");
    let mut grid: [ResolvedBorder; 6] = match style {
        "minimal" => [
            single(0.5, &theme.muted),
            none.clone(),
            single(0.5, &theme.muted),
            none.clone(),
            single(0.5, &theme.muted),
            none,
        ],
        "plain" => std::array::from_fn(|_| none.clone()),
        "banded" => std::array::from_fn(|_| single(0.5, &theme.accent)),
        _ => std::array::from_fn(|_| single(0.7, &theme.accent)),
    };
    if let BlockKind::Table {
        borders: Some(spec),
        ..
    } = &table.kind
    {
        for (index, name) in ["top", "right", "bottom", "left", "inside_h", "inside_v"]
            .iter()
            .enumerate()
        {
            if let Some(border) = spec.side(name) {
                grid[index] = border.resolve(theme);
            }
        }
    }
    grid
}

/// Présentation d'une cellule positionnée d'un bloc tableau.
pub fn cell_presentation(
    theme: &Theme,
    table: &Block,
    position: &CellPosition,
    row_count: usize,
    data_row_count: usize,
) -> CellPresentation {
    let columns = match &table.kind {
        BlockKind::Table { columns, .. } => columns,
        _ => {
            return CellPresentation {
                fill: None,
                text_color: None,
                bold: false,
                vertical_align: "top".into(),
                borders: std::array::from_fn(|_| ResolvedBorder {
                    style: "none".into(),
                    width_pt: 0.0,
                    color: theme.accent.clone(),
                }),
                explicit_background: false,
            }
        }
    };
    let format = table.table_format().unwrap();
    let cell = position.cell;
    let column = columns.get(position.col);
    let is_total = format.total_row
        && position
            .data_row
            .map(|i| i + 1 == data_row_count)
            .unwrap_or(false);
    let header_accent = position.is_header
        && format.header_row
        && matches!(format.style.as_str(), "grid" | "banded");
    let banded = format.banded_rows && position.data_row.map(|i| i % 2 == 0).unwrap_or(false);
    let column_background = column.and_then(|c| c.background.clone());
    let fill = cell
        .background()
        .map(str::to_string)
        .or_else(|| header_accent.then(|| theme.accent.clone()))
        .or_else(|| column_background.clone())
        .or_else(|| banded.then(|| theme.surface.clone()))
        .or_else(|| is_total.then(|| theme.surface.clone()));
    let explicit_background =
        cell.background().is_some() || (column_background.is_some() && !header_accent);
    let bold = (position.is_header && format.header_row) || is_total;
    let text_color = header_accent.then(|| "#ffffff".to_string());
    let vertical_align = cell
        .vertical_align()
        .or_else(|| column.and_then(|c| c.vertical_align.as_deref()))
        .unwrap_or(&format.vertical_align)
        .to_string();

    // Bordures : grille du style/tableau, renforts de ligne de titre
    // et de total, puis bordures propres de la cellule.
    let single = |width_pt: f64, color: &str| ResolvedBorder {
        style: "single".into(),
        width_pt,
        color: color.to_string(),
    };
    let grid = table_borders_resolved(theme, table);
    let col_end = position.col + (cell.colspan() as usize).max(1) - 1;
    let row_end = position.row + (cell.rowspan() as usize).max(1) - 1;
    // Côté de grille correspondant à chaque côté de la cellule.
    let grid_side = [
        if position.row == 0 { 0 } else { 4 },
        if col_end + 1 >= columns.len() { 1 } else { 5 },
        if row_end + 1 >= row_count { 2 } else { 4 },
        if position.col == 0 { 3 } else { 5 },
    ];
    let cell_name = ["top", "right", "bottom", "left"];
    let mut borders: [ResolvedBorder; 4] =
        std::array::from_fn(|side| grid[grid_side[side]].clone());
    // Renforts du style : filet sous la ligne de titre (minimal) et
    // au-dessus de la ligne de total, sauf bordure explicite ci-dessous.
    if format.style == "minimal" && position.is_header && format.header_row {
        borders[2] = single(1.0, &theme.accent);
    }
    if is_total {
        borders[0] = single(1.0, &theme.accent);
    }
    if let Some(spec) = cell.borders() {
        for side in 0..4 {
            if let Some(border) = spec.side(cell_name[side]) {
                borders[side] = border.resolve(theme);
            }
        }
    }
    CellPresentation {
        fill,
        text_color,
        bold,
        vertical_align,
        borders,
        explicit_background,
    }
}

/// Contexte de mise en page d'un bloc (M4.6) : largeur utile héritée
/// (colonnes, cellule de tableau) et fond effectif, pour l'audit.
#[derive(Clone, Debug)]
pub struct BlockContext {
    pub available_width_mm: f64,
    pub in_cell: bool,
    pub background: Option<String>,
    pub foreground: Option<String>,
    pub explicit_background: bool,
}

impl Document {
    /// Contexte de chaque bloc, en descendant dans les colonnes et les
    /// cellules (largeur de colonne résolue moins les marges internes
    /// de cellule, 6 pt de chaque côté comme le rendu).
    pub fn block_contexts(&self, theme: &Theme) -> std::collections::HashMap<String, BlockContext> {
        fn walk(
            blocks: &[&Block],
            ctx: &BlockContext,
            theme: &Theme,
            out: &mut std::collections::HashMap<String, BlockContext>,
        ) {
            for block in blocks {
                out.insert(block.id.clone(), ctx.clone());
                match &block.kind {
                    BlockKind::Columns {
                        count,
                        gutter_mm,
                        blocks: inner,
                    } => {
                        let gutter = gutter_mm.unwrap_or(8.0);
                        let width = (ctx.available_width_mm - (*count as f64 - 1.0) * gutter)
                            / *count as f64;
                        let inner_ctx = BlockContext {
                            available_width_mm: width.max(1.0),
                            ..ctx.clone()
                        };
                        walk(&inner.iter().collect::<Vec<_>>(), &inner_ctx, theme, out);
                    }
                    BlockKind::Table {
                        columns,
                        header,
                        rows,
                        ..
                    } => {
                        let widths = resolve_column_widths_mm(columns, ctx.available_width_mm);
                        let positions = table_cell_positions(columns, header, rows);
                        let row_count = positions.len();
                        for row in &positions {
                            for position in row {
                                if position.cell.blocks().is_empty() {
                                    continue;
                                }
                                let span = (position.cell.colspan() as usize).max(1);
                                let cell_width: f64 =
                                    widths.iter().skip(position.col).take(span).sum();
                                let presentation = cell_presentation(
                                    theme,
                                    block,
                                    position,
                                    row_count,
                                    rows.len(),
                                );
                                let inner_ctx = BlockContext {
                                    available_width_mm: (cell_width - 12.0 * 25.4 / 72.0).max(1.0),
                                    in_cell: true,
                                    background: presentation.fill.clone(),
                                    foreground: presentation.text_color.clone(),
                                    explicit_background: presentation.explicit_background,
                                };
                                walk(
                                    &position.cell.blocks().iter().collect::<Vec<_>>(),
                                    &inner_ctx,
                                    theme,
                                    out,
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut out = std::collections::HashMap::new();
        for section in &self.sections {
            let columns = section.columns.unwrap_or(1).clamp(1, 3);
            let available = if columns > 1 {
                (self.page.text_width_mm() - (columns as f64 - 1.0) * 8.0) / columns as f64
            } else {
                self.page.text_width_mm()
            };
            let ctx = BlockContext {
                available_width_mm: available,
                in_cell: false,
                background: None,
                foreground: None,
                explicit_background: false,
            };
            walk(
                &section.blocks.iter().collect::<Vec<_>>(),
                &ctx,
                theme,
                &mut out,
            );
        }
        out
    }
}

// ------------------------------------------------------------------ M4.7
// Références : légendes numérotées, notes, renvois. Résolutions
// partagées par le backend Typst, l'export DOCX et l'audit, pour que
// les trois voient exactement les mêmes numéros.

/// Légende numérotée résolue (M4.7).
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedCaption {
    /// figure (image) ou table (tableau).
    pub kind: &'static str,
    /// Étiquette affichée : « Figure », « Tableau » ou personnalisée.
    pub label: String,
    /// Numéro dans le compteur de l'étiquette, ordre du document.
    pub number: u32,
    /// Texte de légende libre, s'il y en a un.
    pub caption: Option<String>,
    /// above ou below (défaut : figure below, tableau above).
    pub position: String,
}

impl ResolvedCaption {
    /// « Figure 3 ».
    pub fn label_text(&self) -> String {
        format!("{} {}", self.label, self.number)
    }
    /// « Figure 3 — texte de légende » (ou « Figure 3 » seul).
    pub fn full_text(&self) -> String {
        match self.caption.as_deref().filter(|c| !c.trim().is_empty()) {
            Some(caption) => format!("{} — {}", self.label_text(), caption),
            None => self.label_text(),
        }
    }
}

/// Champs de légende d'un bloc image/tableau, s'il en porte :
/// (caption, caption_numbered, caption_label, caption_position).
#[allow(clippy::type_complexity)]
pub fn caption_fields(
    block: &Block,
) -> Option<(Option<&str>, Option<bool>, Option<&str>, Option<&str>)> {
    match &block.kind {
        BlockKind::Image {
            caption,
            caption_numbered,
            caption_label,
            caption_position,
            ..
        }
        | BlockKind::Table {
            caption,
            caption_numbered,
            caption_label,
            caption_position,
            ..
        } => Some((
            caption.as_deref(),
            *caption_numbered,
            caption_label.as_deref(),
            caption_position.as_deref(),
        )),
        _ => None,
    }
}

impl Document {
    /// Légendes numérotées par identifiant de bloc (M4.7). Un compteur
    /// par étiquette (Figure, Tableau, personnalisée), dans l'ordre du
    /// document, blocs imbriqués en cellule compris. Numérotée si
    /// `caption_numbered: true` ou si `caption_label` est présent.
    pub fn resolved_captions(&self) -> std::collections::HashMap<String, ResolvedCaption> {
        let mut counters: std::collections::HashMap<String, u32> = Default::default();
        let mut out = std::collections::HashMap::new();
        for block in self.iter_blocks() {
            let kind = match &block.kind {
                BlockKind::Image { .. } => "figure",
                BlockKind::Table { .. } => "table",
                _ => continue,
            };
            let Some((caption, numbered, label, position)) = caption_fields(block) else {
                continue;
            };
            if numbered != Some(true) && label.is_none() {
                continue;
            }
            let label = label.map(str::to_string).unwrap_or_else(|| {
                if kind == "figure" {
                    "Figure".into()
                } else {
                    "Tableau".into()
                }
            });
            let counter = counters.entry(label.clone()).or_insert(0);
            *counter += 1;
            out.insert(
                block.id.clone(),
                ResolvedCaption {
                    kind,
                    label,
                    number: *counter,
                    caption: caption.map(str::to_string),
                    position: position.map(str::to_string).unwrap_or_else(|| {
                        if kind == "figure" {
                            "below".into()
                        } else {
                            "above".into()
                        }
                    }),
                },
            );
        }
        out
    }

    /// Entrées d'une table des figures/tableaux (M4.7), ordre du
    /// document : (identifiant du bloc, légende résolue).
    pub fn caption_entries(&self, list_kind: &str) -> Vec<(String, ResolvedCaption)> {
        let captions = self.resolved_captions();
        let wanted = if list_kind == "tables" {
            "table"
        } else {
            "figure"
        };
        self.iter_blocks()
            .into_iter()
            .filter_map(|block| {
                let caption = captions.get(&block.id)?;
                (caption.kind == wanted).then(|| (block.id.clone(), caption.clone()))
            })
            .collect()
    }

    /// Tous les runs du document dans l'ordre de rendu (M4.7) :
    /// sections, colonnes en place, items de liste en profondeur,
    /// cellules de tableau ligne par ligne avec leurs blocs en place.
    /// C'est l'ordre de numérotation des notes.
    pub fn runs_in_render_order(&self) -> Vec<(String, Run)> {
        fn items_runs(block_id: &str, items: &[ListItem], out: &mut Vec<(String, Run)>) {
            for item in items {
                out.extend(item.runs().into_iter().map(|r| (block_id.to_string(), r)));
                items_runs(block_id, item.children(), out);
            }
        }
        fn walk(blocks: &[&Block], out: &mut Vec<(String, Run)>) {
            for block in blocks {
                match &block.kind {
                    BlockKind::Heading { runs, .. }
                    | BlockKind::Paragraph { runs, .. }
                    | BlockKind::Callout { runs, .. } => {
                        out.extend(runs.iter().cloned().map(|r| (block.id.clone(), r)));
                    }
                    BlockKind::List { items, .. } => items_runs(&block.id, items, out),
                    BlockKind::Table {
                        columns,
                        header,
                        rows,
                        ..
                    } => {
                        for row in table_cell_positions(columns, header, rows) {
                            for position in row {
                                out.extend(
                                    position
                                        .cell
                                        .runs()
                                        .into_iter()
                                        .map(|r| (block.id.clone(), r)),
                                );
                                walk(&position.cell.blocks().iter().collect::<Vec<_>>(), out);
                            }
                        }
                    }
                    BlockKind::Columns { blocks: inner, .. } => {
                        walk(&inner.iter().collect::<Vec<_>>(), out)
                    }
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        for section in &self.sections {
            walk(&section.blocks.iter().collect::<Vec<_>>(), &mut out);
        }
        out
    }

    /// Notes de fin dans l'ordre de numérotation (M4.7).
    pub fn endnotes(&self) -> Vec<(String, Note)> {
        self.runs_in_render_order()
            .into_iter()
            .filter_map(|(block, run)| run.endnote.map(|note| (block, *note)))
            .collect()
    }

    /// Notes de bas de page dans l'ordre de numérotation (M4.7).
    pub fn footnotes(&self) -> Vec<(String, Note)> {
        self.runs_in_render_order()
            .into_iter()
            .filter_map(|(block, run)| run.footnote.map(|note| (block, *note)))
            .collect()
    }
}

/// Chiffres romains minuscules pour les marqueurs de notes de fin
/// (M4.7) : 1 -> i, 4 -> iv, 9 -> ix…
pub fn roman_lower(mut n: u32) -> String {
    let table = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, glyph) in table {
        while n >= value {
            out.push_str(glyph);
            n -= value;
        }
    }
    if out.is_empty() {
        out.push('i');
    }
    out
}
