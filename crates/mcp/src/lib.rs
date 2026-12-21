//! Adaptateur MCP stdio de pagette (spec §9.2), via le SDK officiel
//! `rmcp` épinglé. Aucune logique métier : chaque outil traduit ses
//! arguments vers `pagette-service` et renvoie le même payload JSON que
//! le CLI en `structuredContent` (plus le texte JSON pour les clients
//! qui ne lisent que `content`).
//!
//! Espace de travail borné par `--root` (défaut : répertoire courant) :
//! les chemins d'outils sont relatifs à cette racine et confinés par
//! `pagette_service::resolve_in_root` ; les assets du document sont
//! résolus sous la même racine par le World confiné du backend.
//! Aucun réseau.
use std::path::PathBuf;
use std::sync::Arc;

use pagette_service::{Outcome, Status};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListResourcesResult,
    ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse,
    ReadResourceResult, Resource, ResourceContents, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use serde_json::{json, Map, Value};

const INSTRUCTIONS: &str = "pagette : moteur documentaire headless. Boucle agent : \
document_create ou document JSON inline -> document_audit (diagnostics mesurés en mm, score) \
-> document_fix (corrections sûres) ou document_apply_patch -> document_export (PDF/DOCX, \
bloqué tant qu'une erreur subsiste). Publipostage : document_merge (modèle à variables \
typées + enregistrements JSON/CSV, export gardé par enregistrement). Les chemins sont relatifs à l'espace de travail du \
serveur et confinés ; les assets (images) sont référencés par chemin relatif sous la même \
racine, jamais en base64 dans le document. Schéma complet : ressource pagette://schema ; \
catalogue : pagette://diagnostics.";

/// Point d'entrée `pagette mcp [--root <dossier>]`. Bloquant, stdio.
pub fn run(argv: &[String]) -> i32 {
    let mut root = PathBuf::from(".");
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--root" => match argv.get(i + 1) {
                Some(value) => {
                    root = PathBuf::from(value);
                    i += 2;
                }
                None => {
                    eprintln!("pagette mcp : --root exige un dossier.");
                    return 3;
                }
            },
            "--help" | "-h" => {
                println!(
                    "pagette mcp [--root <dossier>]\nServeur MCP stdio, espace de travail borné par --root (défaut : .)."
                );
                return 0;
            }
            other => {
                eprintln!("pagette mcp : option inconnue « {other} ».");
                return 3;
            }
        }
    }
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(e) => {
            eprintln!("pagette mcp : espace de travail illisible : {e}");
            return 3;
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("pagette mcp : runtime impossible : {e}");
            return 4;
        }
    };
    runtime.block_on(async move {
        let server = PagetteMcp {
            root: Arc::new(root),
        };
        match server.serve(rmcp::transport::stdio()).await {
            Ok(service) => match service.waiting().await {
                Ok(_) => 0,
                Err(e) => {
                    eprintln!("pagette mcp : {e}");
                    4
                }
            },
            Err(e) => {
                eprintln!("pagette mcp : démarrage impossible : {e}");
                4
            }
        }
    })
}

#[derive(Clone)]
struct PagetteMcp {
    root: Arc<PathBuf>,
}

// ---------------------------------------------------------------- schémas outils

fn tool_schema(properties: Value, required: &[&str]) -> Arc<Map<String, Value>> {
    let mut schema = Map::new();
    schema.insert("type".into(), json!("object"));
    schema.insert("properties".into(), properties);
    if !required.is_empty() {
        schema.insert("required".into(), json!(required));
    }
    schema.insert("additionalProperties".into(), json!(false));
    Arc::new(schema)
}

fn doc_or_path_properties(extra: Value) -> Value {
    // Source unique : le schéma publié pagette/0.1 est embarqué tel quel
    // comme schéma de l'argument `document` de chaque outil.
    let document_schema: Value = serde_json::from_str(pagette_core::SCHEMA_JSON)
        .unwrap_or_else(|_| json!({"type": "object"}));
    let mut properties = Map::new();
    properties.insert("document".into(), document_schema);
    properties.insert(
        "path".into(),
        json!({"type": "string", "description": "Chemin du document JSON, relatif à l'espace de travail du serveur, confiné. Exclusif avec document."}),
    );
    if let Value::Object(extra) = extra {
        properties.extend(extra);
    }
    Value::Object(properties)
}

fn output_schema() -> Arc<Map<String, Value>> {
    tool_schema(
        json!({
            "ok": {"type": "boolean"},
            "score": {"type": "integer", "description": "Score qualité 0-100 quand applicable"},
            "diagnostics": {"type": "array", "description": "Diagnostics mesurés (code, severity, block, page, bbox_mm, measure, cause, message, fixes)"}
        }),
        &[],
    )
}

fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "document_create",
            "Crée un document pagette/0.1 depuis un thème (rapport, lettre, cours), un titre et des blocs optionnels. Avec path, écrit le JSON dans l'espace de travail. Renvoie le document créé.",
            tool_schema(
                json!({
                    "theme": {"type": "string", "enum": ["rapport", "lettre", "cours"], "default": "rapport"},
                    "title": {"type": "string", "default": "Sans titre"},
                    "id": {"type": "string", "description": "Identifiant du document (défaut : nom du fichier ou « document »)"},
                    "blocks": {"type": "array", "description": "Blocs de la section corps (heading, paragraph, table, image, callout, columns, toc, page_break…). Schéma : pagette://schema"},
                    "path": {"type": "string", "description": "Où écrire le document, relatif à l'espace de travail. Sans path, rien n'est écrit."},
                    "force": {"type": "boolean", "default": false, "description": "Écraser un fichier existant"}
                }),
                &[],
            ),
        ),
        Tool::new(
            "document_validate",
            "Valide un document (schéma + règles) sans rendu. Erreurs localisées par chemin JSON.",
            tool_schema(doc_or_path_properties(json!({})), &[]),
        ),
        Tool::new(
            "document_audit",
            "Met le document en page et l'audite géométriquement : diagnostics mesurés en millimètres (débordements, titres orphelins, colonnes…), score qualité 0-100, pages. C'est l'outil central de la boucle de correction.",
            tool_schema(doc_or_path_properties(json!({})), &[]),
        ),
        Tool::new(
            "document_fix",
            "Applique les corrections automatiques sûres en boucle fix -> ré-audit, sans régression. Renvoie le rapport avant/après et le document corrigé ; avec path, écrit <nom>.fixed.json sauf out/dry_run.",
            tool_schema(
                doc_or_path_properties(json!({
                    "dry_run": {"type": "boolean", "default": false},
                    "out": {"type": "string", "description": "Chemin de sortie du document corrigé, relatif à l'espace de travail"}
                })),
                &[],
            ),
        ),
        Tool::new(
            "document_apply_patch",
            "Applique un patch transactionnel {operations:[…]} (insert_block, update_block, delete_block, move_block, set_theme, set_page, set_section_header/footer, set_table_column_width, add_table_row, replace_text). dry_run simule ; mode strict rejette un patch qui dégrade le score, permissive l'applique avec avertissement.",
            tool_schema(
                doc_or_path_properties(json!({
                    "patch": {"description": "Patch {operations:[…], dry_run?} ou liste d'opérations"},
                    "dry_run": {"type": "boolean", "default": false},
                    "permissive": {"type": "boolean", "default": false},
                    "out": {"type": "string", "description": "Chemin de sortie, relatif à l'espace de travail (défaut : réécrit path)"}
                })),
                &["patch"],
            ),
        ),
        Tool::new(
            "document_export",
            "Exporte PDF et/ou DOCX éditable dans l'espace de travail. Bloqué tant qu'un diagnostic erreur subsiste, sauf force=true explicite.",
            tool_schema(
                doc_or_path_properties(json!({
                    "to": {"type": "array", "items": {"type": "string", "enum": ["pdf", "docx"]}, "default": ["pdf", "docx"]},
                    "out": {"type": "string", "default": "dist", "description": "Dossier de sortie relatif à l'espace de travail"},
                    "force": {"type": "boolean", "default": false}
                })),
                &[],
            ),
        ),
        Tool::new(
            "document_merge",
            "Publipostage (M4.8) : modèle à variables typées ({{nom}}, champs field) + enregistrements JSON (records) ou CSV (records_csv ou records_path confiné). Mode separate : un document par enregistrement ; combined : un document multi-sections, défectueux exclus. Export gardé par enregistrement (manquante/type incorrect = rapporté, les autres passent), fichiers écrits dans l'espace de travail, rapport par enregistrement.",
            tool_schema(
                doc_or_path_properties(json!({
                    "records": {"description": "Enregistrements JSON : liste d'objets scalaires ou {records: [...]} (maximum 200)"},
                    "records_csv": {"type": "string", "description": "Enregistrements CSV (en-tête = variables, délimiteur ; , ou tabulation détecté, maximum 2 Mio)"},
                    "records_path": {"type": "string", "description": "Fichier d'enregistrements JSON/CSV relatif à l'espace de travail, confiné"},
                    "mode": {"type": "string", "enum": ["separate", "combined"], "default": "separate"},
                    "to": {"type": "array", "items": {"type": "string", "enum": ["pdf", "docx", "json"]}, "default": ["pdf", "docx"]},
                    "out": {"type": "string", "default": "dist/fusion", "description": "Dossier de sortie relatif à l'espace de travail"},
                    "force": {"type": "boolean", "default": false},
                    "now": {"type": "string", "description": "Instant figé ISO pour date/heure (reproductibilité)"},
                    "delimiter": {"type": "string", "enum": [";", ",", "tab"], "description": "Délimiteur CSV imposé"}
                })),
                &[],
            ),
        ),
        Tool::new(
            "document_preview",
            "Aperçus PNG par page dans l'espace de travail, pour contrôle visuel optionnel.",
            tool_schema(
                doc_or_path_properties(json!({
                    "pages": {"type": "string", "description": "« 1-3 », « 1,4 » ; défaut toutes"},
                    "dpi": {"type": "number", "default": 150},
                    "out": {"type": "string", "default": "apercu"}
                })),
                &[],
            ),
        ),
        Tool::new(
            "document_inspect",
            "Structure du document : blocs, types, pages et fragments géométriques mesurés.",
            tool_schema(doc_or_path_properties(json!({})), &[]),
        ),
        Tool::new(
            "pagette_schema",
            "Schéma JSON pagette/0.1 complet (source unique), ou résumé avec summary=true.",
            tool_schema(json!({"summary": {"type": "boolean", "default": false}}), &[]),
        ),
        Tool::new(
            "pagette_diagnostics",
            "Catalogue des 17 diagnostics (+ garde moteur) : sévérités, mesures, corrections sûres.",
            tool_schema(json!({}), &[]),
        ),
        Tool::new(
            "pagette_doctor",
            "Versions, backend, polices embarquées, limites et limites connues du moteur.",
            tool_schema(json!({}), &[]),
        ),
    ]
    .into_iter()
    .map(|tool| tool.with_raw_output_schema(output_schema()))
    .collect()
}

// ---------------------------------------------------------------- ressources

const EXAMPLE_DEFECTUEUX: &str = include_str!("../../../examples/rapport-defectueux.json");
const EXAMPLE_COMPLET: &str = include_str!("../../../examples/exemple-complet.json");
const EXAMPLE_TYPOGRAPHIE: &str = include_str!("../../../examples/typographie.json");
const EXAMPLE_LISTES_TABLEAUX: &str = include_str!("../../../examples/listes-tableaux.json");
const EXAMPLE_REFERENCES: &str = include_str!("../../../examples/references.json");
const EXAMPLE_PUBLIPOSTAGE: &str = include_str!("../../../examples/publipostage.json");

fn resources() -> Vec<Resource> {
    let make = |uri: &str, name: &str, description: &str| {
        let mut resource = Resource::new(uri, name);
        resource.description = Some(description.into());
        resource.mime_type = Some("application/json".into());
        resource
    };
    vec![
        make(
            "pagette://schema",
            "schema",
            "Schéma JSON pagette/0.1, source unique des trois interfaces",
        ),
        make(
            "pagette://diagnostics",
            "diagnostics",
            "Catalogue des diagnostics de mise en page",
        ),
        make("pagette://themes", "themes", "Thèmes fournis"),
        make(
            "pagette://examples/rapport-defectueux",
            "rapport-defectueux",
            "Exemple volontairement défectueux : tableau qui déborde de 26,1 mm, score 75",
        ),
        make(
            "pagette://examples/exemple-complet",
            "exemple-complet",
            "Exemple complet propre, score 100 (asset assets/banniere.png sous la racine)",
        ),
        make(
            "pagette://examples/typographie",
            "typographie",
            "Exemple typographie fine M4.5 propre, score 100 (alignements, retraits, tabulations, runs)",
        ),
        make(
            "pagette://examples/references",
            "references",
            "Exemple références M4.7 propre, score 100 (notes de bas de page et de fin, légendes numérotées, tables des figures/tableaux, renvois croisés ; asset assets/banniere.png sous la racine)",
        ),
        make(
            "pagette://examples/publipostage",
            "publipostage",
            "Modèle de publipostage M4.8 propre, score 100 (variables typées, calculées, champs date/titre/variable/merge_field/if, condition de bloc ; enregistrements exemples dans examples/publipostage-enregistrements.json/.csv)",
        ),
        make(
            "pagette://examples/listes-tableaux",
            "listes-tableaux",
            "Exemple listes et tableaux pro M4.6 propre, score 100 (numérotation, reprise, cases à cocher, styles de tableau, contenu riche en cellule ; asset assets/banniere.png sous la racine)",
        ),
    ]
}

fn read_resource_text(uri: &str) -> Option<String> {
    match uri {
        "pagette://schema" => Some(pagette_core::SCHEMA_JSON.to_string()),
        "pagette://diagnostics" => {
            Some(pagette_service::diagnostics_catalogue().payload.to_string())
        }
        "pagette://themes" => Some(pagette_service::themes().to_string()),
        "pagette://examples/rapport-defectueux" => Some(EXAMPLE_DEFECTUEUX.to_string()),
        "pagette://examples/exemple-complet" => Some(EXAMPLE_COMPLET.to_string()),
        "pagette://examples/typographie" => Some(EXAMPLE_TYPOGRAPHIE.to_string()),
        "pagette://examples/listes-tableaux" => Some(EXAMPLE_LISTES_TABLEAUX.to_string()),
        "pagette://examples/references" => Some(EXAMPLE_REFERENCES.to_string()),
        "pagette://examples/publipostage" => Some(EXAMPLE_PUBLIPOSTAGE.to_string()),
        _ => None,
    }
}

// ---------------------------------------------------------------- appels

fn arg_str<'a>(args: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str)
}

fn arg_bool(args: &Map<String, Value>, name: &str) -> bool {
    args.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn error_outcome(message: String) -> Outcome {
    Outcome {
        payload: json!({"ok": false, "error": message}),
        status: Status::Invalid,
    }
}

fn engine_outcome(message: String) -> Outcome {
    Outcome {
        payload: json!({"ok": false, "error": message}),
        status: Status::Engine,
    }
}

impl PagetteMcp {
    /// Document inline ou chargé depuis `path` confiné. Renvoie aussi le
    /// chemin résolu quand il vient d'un fichier (écritures fix/apply).
    fn load_document(
        &self,
        args: &Map<String, Value>,
    ) -> Result<(Value, Option<PathBuf>), Outcome> {
        match (args.get("document"), arg_str(args, "path")) {
            (Some(_), Some(_)) => Err(error_outcome(
                "document et path sont exclusifs : fournissez l'un des deux.".into(),
            )),
            (Some(document), None) => Ok((document.clone(), None)),
            (None, Some(path)) => {
                let resolved =
                    pagette_service::resolve_in_root(&self.root, path).map_err(error_outcome)?;
                let document = pagette_service::load_json_file(&resolved).map_err(error_outcome)?;
                Ok((document, Some(resolved)))
            }
            (None, None) => Err(error_outcome(
                "document (inline) ou path (relatif à l'espace de travail) requis.".into(),
            )),
        }
    }

    fn resolve_out(&self, args: &Map<String, Value>, default: &str) -> Result<PathBuf, Outcome> {
        let out = arg_str(args, "out").unwrap_or(default);
        pagette_service::resolve_in_root(&self.root, out).map_err(error_outcome)
    }

    fn call(&self, name: &str, args: &Map<String, Value>) -> Outcome {
        match name {
            "document_create" => self.create(args),
            "document_validate" => match self.load_document(args) {
                Ok((document, _)) => pagette_service::validate(&document),
                Err(outcome) => outcome,
            },
            "document_audit" => match self.load_document(args) {
                Ok((document, _)) => pagette_service::audit(&document, &self.root),
                Err(outcome) => outcome,
            },
            "document_inspect" => match self.load_document(args) {
                Ok((document, _)) => pagette_service::inspect(&document, &self.root),
                Err(outcome) => outcome,
            },
            "document_fix" => self.fix(args),
            "document_apply_patch" => self.apply_patch(args),
            "document_export" => self.export(args),
            "document_merge" => self.merge(args),
            "document_preview" => self.preview(args),
            "pagette_schema" => pagette_service::schema(arg_bool(args, "summary")),
            "pagette_diagnostics" => pagette_service::diagnostics_catalogue(),
            "pagette_doctor" => pagette_service::doctor(),
            other => error_outcome(format!("outil inconnu « {other} ».")),
        }
    }

    fn create(&self, args: &Map<String, Value>) -> Outcome {
        let theme = arg_str(args, "theme").unwrap_or("rapport");
        let title = arg_str(args, "title").unwrap_or("Sans titre");
        let path = arg_str(args, "path");
        let id = arg_str(args, "id").map(str::to_string).unwrap_or_else(|| {
            path.and_then(|p| {
                std::path::Path::new(p)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "document".into())
        });
        let document = match pagette_service::create_document(
            theme,
            title,
            &id,
            args.get("blocks").cloned(),
        ) {
            Ok(document) => document,
            Err(e) => return error_outcome(e),
        };
        let mut payload = json!({"ok": true, "theme": theme, "document": document});
        if let Some(path) = path {
            let resolved = match pagette_service::resolve_in_root(&self.root, path) {
                Ok(resolved) => resolved,
                Err(e) => return error_outcome(e),
            };
            if resolved.exists() && !arg_bool(args, "force") {
                return error_outcome(format!("{path} existe déjà (force=true pour écraser)."));
            }
            if let Err(e) = pagette_service::write_json_file(&resolved, &payload["document"]) {
                return engine_outcome(e);
            }
            payload["written"] = json!(resolved.display().to_string());
        }
        Outcome {
            payload,
            status: Status::Ok,
        }
    }

    fn fix(&self, args: &Map<String, Value>) -> Outcome {
        let (document, source_path) = match self.load_document(args) {
            Ok(loaded) => loaded,
            Err(outcome) => return outcome,
        };
        let (mut outcome, corrected) = pagette_service::fix(&document, &self.root);
        if let Some(corrected) = corrected {
            outcome.payload["document"] = corrected.clone();
            if arg_bool(args, "dry_run") {
                outcome.payload["dry_run"] = json!(true);
            } else if arg_str(args, "out").is_some() || source_path.is_some() {
                let out = if let Some(out) = arg_str(args, "out") {
                    match pagette_service::resolve_in_root(&self.root, out) {
                        Ok(resolved) => resolved,
                        Err(e) => return error_outcome(e),
                    }
                } else {
                    source_path
                        .as_ref()
                        .expect("source_path vérifié")
                        .with_extension("fixed.json")
                };
                if let Err(e) = pagette_service::write_json_file(&out, &corrected) {
                    return engine_outcome(e);
                }
                outcome.payload["written"] = json!(out.display().to_string());
            }
        }
        outcome
    }

    fn apply_patch(&self, args: &Map<String, Value>) -> Outcome {
        let Some(patch) = args.get("patch") else {
            return error_outcome("patch requis.".into());
        };
        let (document, source_path) = match self.load_document(args) {
            Ok(loaded) => loaded,
            Err(outcome) => return outcome,
        };
        let (mut outcome, patched) = pagette_service::apply_patch(
            &document,
            patch,
            &self.root,
            arg_bool(args, "permissive"),
            arg_bool(args, "dry_run"),
        );
        if let Some(patched) = patched {
            outcome.payload["document"] = patched.clone();
            let dry_run = outcome
                .payload
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !dry_run && (arg_str(args, "out").is_some() || source_path.is_some()) {
                let out = if let Some(out) = arg_str(args, "out") {
                    match pagette_service::resolve_in_root(&self.root, out) {
                        Ok(resolved) => resolved,
                        Err(e) => return error_outcome(e),
                    }
                } else {
                    source_path.expect("source_path vérifié")
                };
                if let Err(e) = pagette_service::write_json_file(&out, &patched) {
                    return engine_outcome(e);
                }
                outcome.payload["written"] = json!(out.display().to_string());
            }
        }
        outcome
    }

    fn export(&self, args: &Map<String, Value>) -> Outcome {
        let (document, _) = match self.load_document(args) {
            Ok(loaded) => loaded,
            Err(outcome) => return outcome,
        };
        let formats: Vec<String> = match args.get("to") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(|f| f.to_ascii_lowercase())
                .collect(),
            Some(Value::String(text)) => text
                .split(',')
                .map(|f| f.trim().to_ascii_lowercase())
                .filter(|f| !f.is_empty())
                .collect(),
            _ => vec!["pdf".into(), "docx".into()],
        };
        let out_dir = match self.resolve_out(args, "dist") {
            Ok(dir) => dir,
            Err(outcome) => return outcome,
        };
        pagette_service::export(
            &document,
            &self.root,
            &formats,
            arg_bool(args, "force"),
            Some(&out_dir),
        )
    }

    fn merge(&self, args: &Map<String, Value>) -> Outcome {
        let (document, _) = match self.load_document(args) {
            Ok(loaded) => loaded,
            Err(outcome) => return outcome,
        };
        let sources = [
            args.get("records").is_some(),
            arg_str(args, "records_csv").is_some(),
            arg_str(args, "records_path").is_some(),
        ];
        if sources.iter().filter(|present| **present).count() != 1 {
            return error_outcome(
                "une seule source d'enregistrements requise : records, records_csv ou records_path."
                    .into(),
            );
        }
        let records = if let Some(records) = args.get("records") {
            pagette_service::RecordsInput::Json(records.clone())
        } else if let Some(csv) = arg_str(args, "records_csv") {
            pagette_service::RecordsInput::Csv(csv.to_string())
        } else {
            let path = arg_str(args, "records_path").unwrap_or_default();
            let resolved = match pagette_service::resolve_in_root(&self.root, path) {
                Ok(resolved) => resolved,
                Err(e) => return error_outcome(e),
            };
            match pagette_service::load_records_file(&resolved) {
                Ok(records) => records,
                Err(e) => return error_outcome(e),
            }
        };
        let formats: Vec<String> = match args.get("to") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(|f| f.to_ascii_lowercase())
                .collect(),
            Some(Value::String(text)) => text
                .split(',')
                .map(|f| f.trim().to_ascii_lowercase())
                .filter(|f| !f.is_empty())
                .collect(),
            _ => vec!["pdf".into(), "docx".into()],
        };
        let out_dir = match self.resolve_out(args, "dist/fusion") {
            Ok(dir) => dir,
            Err(outcome) => return outcome,
        };
        pagette_service::merge(
            &document,
            records,
            &self.root,
            &pagette_service::MergeOptions {
                mode: arg_str(args, "mode").unwrap_or("separate").to_string(),
                formats,
                force: arg_bool(args, "force"),
                now: arg_str(args, "now").map(str::to_string),
                delimiter: match arg_str(args, "delimiter") {
                    Some(";") => Some(';'),
                    Some(",") => Some(','),
                    Some("tab") => Some('\t'),
                    _ => None,
                },
            },
            Some(&out_dir),
        )
    }

    fn preview(&self, args: &Map<String, Value>) -> Outcome {
        let (document, _) = match self.load_document(args) {
            Ok(loaded) => loaded,
            Err(outcome) => return outcome,
        };
        let dpi = args.get("dpi").and_then(Value::as_f64).unwrap_or(150.0);
        let out_dir = match self.resolve_out(args, "apercu") {
            Ok(dir) => dir,
            Err(outcome) => return outcome,
        };
        pagette_service::preview(
            &document,
            &self.root,
            arg_str(args, "pages"),
            dpi,
            Some(&out_dir),
        )
    }
}

impl ServerHandler for PagetteMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
        .with_server_info(Implementation::new("pagette", pagette_service::VERSION))
        .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        tools().into_iter().find(|tool| tool.name == name)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let name = request.name.to_string();
        let args = request.arguments.unwrap_or_default();
        // Le travail est CPU synchrone (Typst) : hors du runtime async.
        let server = self.clone();
        let outcome = tokio::task::spawn_blocking(move || server.call(&name, &args))
            .await
            .unwrap_or_else(|e| engine_outcome(format!("tâche interrompue : {e}")));
        let result = if outcome.status == Status::Ok {
            CallToolResult::structured(outcome.payload)
        } else {
            // Même payload que le CLI, isError pour signaler le statut
            // non nul (diagnostics bloquants, entrée invalide, moteur).
            CallToolResult::structured_error(outcome.payload)
        };
        Ok(CallToolResponse::Complete(result))
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Ok(ListResourcesResult::with_all_items(resources()))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        match read_resource_text(&request.uri) {
            Some(text) => Ok(ReadResourceResponse::Complete(ReadResourceResult::new(
                vec![ResourceContents::text(text, request.uri)],
            ))),
            None => Err(McpError::resource_not_found(
                format!("ressource inconnue « {} »", request.uri),
                None,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outils_spec_presents() {
        let names: Vec<String> = tools().iter().map(|t| t.name.to_string()).collect();
        for expected in [
            "document_create",
            "document_apply_patch",
            "document_validate",
            "document_audit",
            "document_fix",
            "document_export",
            "document_merge",
            "document_inspect",
            "pagette_schema",
            "pagette_diagnostics",
            "pagette_doctor",
        ] {
            assert!(names.iter().any(|n| n == expected), "{expected} manquant");
        }
    }

    #[test]
    fn chemins_confines() {
        let server = PagetteMcp {
            root: Arc::new(std::env::temp_dir()),
        };
        let mut args = Map::new();
        args.insert("path".into(), json!("../etc/passwd"));
        let outcome = server.call("document_audit", &args);
        assert_eq!(outcome.status, Status::Invalid);
        assert!(outcome.payload["error"]
            .as_str()
            .unwrap()
            .contains("hors espace"));
    }
}
