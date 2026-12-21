//! Opérations pagette partagées par les trois adaptateurs (CLI, MCP, API).
//!
//! C'est ici, et seulement ici, que vivent audit, correction, patch,
//! export et aperçu : les adaptateurs traduisent leur transport (fichiers
//! et codes de sortie, outils MCP, HTTP) vers ces fonctions et ne
//! contiennent aucune logique métier (spec §10). Même document + même
//! racine = même payload JSON sur les trois interfaces, `duration_ms`
//! excepté.
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use pagette_core::model::THEME_NAMES;
use pagette_core::{audit as core_audit, parse_document, patch, score, validate_value, Document};
use serde_json::{json, Value};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Issue d'une opération, traduite par chaque adaptateur :
/// CLI 0/2/3/4, HTTP 200/422/400/500, MCP `isError` si non `Ok`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    /// Diagnostics bloquants (export gardé, patch rejeté, erreurs restantes).
    Blocked,
    /// Entrée invalide (validation, patch inapplicable, chemin refusé).
    Invalid,
    /// Erreur moteur (compilation, écriture).
    Engine,
}

impl Status {
    pub fn cli_code(self) -> i32 {
        match self {
            Status::Ok => 0,
            Status::Blocked => 2,
            Status::Invalid => 3,
            Status::Engine => 4,
        }
    }
    pub fn http_code(self) -> u16 {
        match self {
            Status::Ok => 200,
            Status::Blocked => 422,
            Status::Invalid => 400,
            Status::Engine => 500,
        }
    }
}

pub struct Outcome {
    pub payload: Value,
    pub status: Status,
}

fn outcome(payload: Value, status: Status) -> Outcome {
    Outcome { payload, status }
}

fn engine_error(message: String) -> Outcome {
    outcome(json!({"ok": false, "error": message}), Status::Engine)
}

fn invalid_error(message: String) -> Outcome {
    outcome(json!({"ok": false, "error": message}), Status::Invalid)
}

// ---------------------------------------------------------------- confinement

/// Résout `relative` sous `root` en refusant toute sortie d'espace :
/// chemin absolu, `..` qui remonte au-dessus de la racine, et — si la
/// cible existe — lien symbolique pointant dehors. La cible n'a pas
/// besoin d'exister (écritures), le contrôle lexical s'applique alors,
/// complété par la canonicalisation du plus long préfixe existant.
pub fn resolve_in_root(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let rel = Path::new(relative);
    if rel.is_absolute() {
        return Err(format!(
            "chemin absolu refusé : « {relative} » (relatif à l'espace de travail attendu)."
        ));
    }
    let mut normalized = PathBuf::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(format!(
                        "chemin hors espace de travail refusé : « {relative} »."
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "chemin refusé : « {relative} » (relatif à l'espace de travail attendu)."
                ))
            }
        }
    }
    let root_canon = root
        .canonicalize()
        .map_err(|e| format!("espace de travail illisible {} : {e}", root.display()))?;
    let joined = root_canon.join(&normalized);
    // Plus long préfixe existant canonicalisé : attrape les liens
    // symboliques intermédiaires qui sortiraient de la racine.
    let mut prefix = joined.clone();
    loop {
        if let Ok(canon) = prefix.canonicalize() {
            if !canon.starts_with(&root_canon) {
                return Err(format!(
                    "chemin hors espace de travail refusé : « {relative} »."
                ));
            }
            break;
        }
        if !prefix.pop() {
            break;
        }
    }
    Ok(joined)
}

/// Charge un JSON borné (même budget que le modèle) depuis un fichier.
pub fn load_json_file(path: &Path) -> Result<Value, String> {
    let meta =
        std::fs::metadata(path).map_err(|_| format!("fichier introuvable : {}", path.display()))?;
    if meta.len() as usize > pagette_core::validate::MAX_JSON_BYTES {
        return Err(format!(
            "document trop volumineux : {} octets (maximum {}).",
            meta.len(),
            pagette_core::validate::MAX_JSON_BYTES
        ));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("lecture impossible {} : {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("JSON invalide dans {} : {e}", path.display()))
}

pub fn write_json_file(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("création de {} : {e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    std::fs::write(path, format!("{text}\n"))
        .map_err(|e| format!("écriture de {} : {e}", path.display()))
}

// ---------------------------------------------------------------- audit interne

struct Audited {
    document: Document,
    compiled: pagette_backend_typst::Compiled,
    diagnostics: Vec<pagette_core::Diagnostic>,
    score: i64,
}

impl Audited {
    fn has_error(&self) -> bool {
        self.diagnostics.iter().any(|d| d.severity == "error")
    }
}

enum AuditResult {
    Audited(Box<Audited>),
    Invalid(Vec<pagette_core::ValidationError>),
    Engine(String),
}

fn audit_value(value: &Value, root: &Path) -> AuditResult {
    let errors = validate_value(value);
    if !errors.is_empty() {
        return AuditResult::Invalid(errors);
    }
    let document = match parse_document(value) {
        Ok(document) => document,
        Err(e) => return AuditResult::Engine(e),
    };
    // Champs/variables (M4.8) : une seule résolution native pour le
    // rendu, l'audit et l'export (instantanés date/heure identiques).
    let resolved = pagette_core::fields::resolve_document(
        &document,
        &pagette_core::fields::ResolveOptions::default(),
    )
    .document;
    let compiled = match pagette_backend_typst::compile(&resolved, root) {
        Ok(compiled) => compiled,
        Err(e) => return AuditResult::Engine(e),
    };
    let diagnostics = core_audit(&document, &compiled.layout);
    let document = resolved;
    let score = score(&diagnostics);
    AuditResult::Audited(Box::new(Audited {
        document,
        compiled,
        diagnostics,
        score,
    }))
}

fn invalid_payload(errors: &[pagette_core::ValidationError], started: Instant) -> Value {
    json!({
        "ok": false,
        "valid": false,
        "validation_errors": errors,
        "diagnostics": [],
        "score": 0,
        "duration_ms": started.elapsed().as_millis() as u64,
    })
}

// ---------------------------------------------------------------- opérations

/// Crée un document depuis un thème, un titre et des blocs optionnels
/// (spec §9.2 `document_create`, CLI `init`).
pub fn create_document(
    theme: &str,
    title: &str,
    id: &str,
    blocks: Option<Value>,
) -> Result<Value, String> {
    if !THEME_NAMES.contains(&theme) {
        return Err(format!(
            "thème inconnu « {theme} » ({}).",
            THEME_NAMES.join(", ")
        ));
    }
    let blocks = match blocks {
        Some(Value::Array(blocks)) if !blocks.is_empty() => Value::Array(blocks),
        Some(_) => return Err("blocks : liste de blocs non vide attendue.".into()),
        None => json!([
            {"id": "titre", "type": "heading", "level": 1, "text": title},
            {"id": "intro", "type": "paragraph",
             "runs": [{"text": "Premier paragraphe. Remplacez ce texte, puis lancez pagette audit."}]}
        ]),
    };
    let document = json!({
        "schema": pagette_core::SCHEMA_ID,
        "id": id,
        "metadata": {"title": title, "lang": "fr"},
        "page": {"size": "A4", "margins_mm": {"top": 20, "right": 18, "bottom": 20, "left": 18}},
        "theme": theme,
        "sections": [{
            "id": "corps",
            "footer": {"text": "{page}/{pages}"},
            "blocks": blocks
        }]
    });
    let errors = validate_value(&document);
    if errors.is_empty() {
        Ok(document)
    } else {
        Err(format!(
            "document créé invalide : {}",
            serde_json::to_string(&errors).unwrap_or_default()
        ))
    }
}

pub fn validate(document: &Value) -> Outcome {
    let errors = validate_value(document);
    let ok = errors.is_empty();
    outcome(
        json!({"ok": ok, "validation_errors": errors}),
        if ok { Status::Ok } else { Status::Invalid },
    )
}

pub fn audit(document: &Value, root: &Path) -> Outcome {
    let started = Instant::now();
    match audit_value(document, root) {
        AuditResult::Invalid(errors) => outcome(invalid_payload(&errors, started), Status::Invalid),
        AuditResult::Engine(e) => engine_error(e),
        AuditResult::Audited(audited) => {
            let has_error = audited.has_error();
            outcome(
                json!({
                    "ok": audited.score == 100 || !has_error,
                    "valid": true,
                    "document": audited.document.id,
                    "pages": audited.compiled.layout.pages,
                    "diagnostics": audited.diagnostics,
                    "score": audited.score,
                    "duration_ms": started.elapsed().as_millis() as u64,
                }),
                if has_error {
                    Status::Blocked
                } else {
                    Status::Ok
                },
            )
        }
    }
}

fn safe_fix_operations(diagnostics: &[pagette_core::Diagnostic]) -> Vec<Value> {
    let mut operations: Vec<Value> = Vec::new();
    for diagnostic in diagnostics {
        for fix in &diagnostic.fixes {
            if fix.kind == "auto" && fix.safe {
                if let Some(patch) = &fix.patch {
                    for operation in patch {
                        if !operations.contains(operation) {
                            operations.push(operation.clone());
                        }
                    }
                    break;
                }
            }
        }
    }
    operations
}

/// Corrections sûres en boucle fix → ré-audit (max 8 itérations, rejet
/// rapporté si régression). Renvoie le rapport et le document corrigé.
pub fn fix(document: &Value, root: &Path) -> (Outcome, Option<Value>) {
    let started = Instant::now();
    let before = match audit_value(document, root) {
        AuditResult::Invalid(errors) => {
            return (
                outcome(invalid_payload(&errors, started), Status::Invalid),
                None,
            )
        }
        AuditResult::Engine(e) => return (engine_error(e), None),
        AuditResult::Audited(audited) => audited,
    };
    let mut current_value = document.clone();
    let mut current_score = before.score;
    let mut current_diagnostics = before.diagnostics.clone();
    let mut current_pages = before.compiled.layout.pages;
    let mut all_changes: Vec<Value> = Vec::new();
    let mut iterations: Vec<Value> = Vec::new();
    let mut rejected: Option<Value> = None;
    for iteration in 1..=8usize {
        let operations = safe_fix_operations(&current_diagnostics);
        if operations.is_empty() {
            break;
        }
        let codes_before: Vec<&str> = current_diagnostics
            .iter()
            .map(|d| d.code.as_str())
            .collect();
        let (candidate, changes) = match patch::apply_operations(&current_value, &operations) {
            Ok(result) => result,
            Err(e) => {
                rejected = Some(json!({
                    "iteration": iteration,
                    "reason": format!("patch inapplicable : {e}"),
                    "operations": operations,
                }));
                break;
            }
        };
        let audited = match audit_value(&candidate, root) {
            AuditResult::Invalid(errors) => {
                return (
                    outcome(invalid_payload(&errors, started), Status::Invalid),
                    None,
                )
            }
            AuditResult::Engine(e) => return (engine_error(e), None),
            AuditResult::Audited(audited) => audited,
        };
        let had_error = current_diagnostics.iter().any(|d| d.severity == "error");
        let has_error = audited.has_error();
        if audited.score < current_score || (has_error && !had_error) {
            rejected = Some(json!({
                "iteration": iteration,
                "reason": "régression détectée, itération rejetée",
                "score_before": current_score,
                "score_after": audited.score,
                "codes_before": codes_before,
                "codes_after": audited.diagnostics.iter().map(|d| d.code.as_str()).collect::<Vec<_>>(),
            }));
            break;
        }
        iterations.push(json!({
            "iteration": iteration,
            "score_before": current_score,
            "score_after": audited.score,
            "codes_before": codes_before,
            "codes_after": audited.diagnostics.iter().map(|d| d.code.as_str()).collect::<Vec<_>>(),
            "operations": operations.len(),
        }));
        all_changes.extend(changes);
        current_value = candidate;
        current_score = audited.score;
        current_pages = audited.compiled.layout.pages;
        current_diagnostics = audited.diagnostics;
        if current_diagnostics.is_empty() {
            break;
        }
    }
    let ok = !current_diagnostics.iter().any(|d| d.severity == "error");
    let mut report = json!({
        "ok": ok,
        "before": {"score": before.score, "diagnostics": before.diagnostics},
        "after": {"score": current_score, "diagnostics": current_diagnostics,
                  "pages": current_pages},
        "changes": all_changes,
        "iterations": iterations,
        "duration_ms": started.elapsed().as_millis() as u64,
    });
    if let Some(rejected) = rejected {
        report["rejected_iteration"] = rejected;
    }
    (
        outcome(report, if ok { Status::Ok } else { Status::Blocked }),
        Some(current_value),
    )
}

/// Patch transactionnel : dry-run, rejet strict si dégradation du score.
pub fn apply_patch(
    document: &Value,
    patch_value: &Value,
    root: &Path,
    permissive: bool,
    dry_run_flag: bool,
) -> (Outcome, Option<Value>) {
    let started = Instant::now();
    let (operations, patch_dry_run) = match patch_value {
        Value::Array(ops) => (ops.clone(), false),
        Value::Object(obj) => match obj.get("operations").and_then(Value::as_array) {
            Some(ops) => (
                ops.clone(),
                obj.get("dry_run").and_then(Value::as_bool).unwrap_or(false),
            ),
            None => {
                return (
                    invalid_error("patch : champ « operations » (liste) requis.".into()),
                    None,
                )
            }
        },
        _ => {
            return (
                invalid_error("patch : objet {operations:[…]} ou liste attendue.".into()),
                None,
            )
        }
    };
    let dry_run = patch_dry_run || dry_run_flag;
    let before = match audit_value(document, root) {
        AuditResult::Invalid(errors) => {
            return (
                outcome(invalid_payload(&errors, started), Status::Invalid),
                None,
            )
        }
        AuditResult::Engine(e) => return (engine_error(e), None),
        AuditResult::Audited(audited) => audited,
    };
    let (patched, changes) = match patch::apply_operations(document, &operations) {
        Ok(result) => result,
        Err(e) => return (invalid_error(e.to_string()), None),
    };
    let validation = validate_value(&patched);
    if !validation.is_empty() {
        return (
            outcome(
                json!({"ok": false, "applied": false, "reason": "document_invalide_apres_patch",
                       "validation_errors": validation,
                       "before": {"score": before.score}}),
                Status::Invalid,
            ),
            None,
        );
    }
    let after = match audit_value(&patched, root) {
        AuditResult::Invalid(errors) => {
            return (
                outcome(invalid_payload(&errors, started), Status::Invalid),
                None,
            )
        }
        AuditResult::Engine(e) => return (engine_error(e), None),
        AuditResult::Audited(audited) => audited,
    };
    let degraded = after.score < before.score;
    let new_error = after.has_error() && !before.has_error();
    if (degraded || new_error) && !permissive {
        return (
            outcome(
                json!({
                    "ok": false, "applied": false, "reason": "patch_degrade_le_score",
                    "message": "Patch rejeté en mode strict : le score qualité se dégrade. Utilisez --permissive pour l'appliquer avec avertissement.",
                    "before": {"score": before.score, "diagnostics": before.diagnostics},
                    "after": {"score": after.score, "diagnostics": after.diagnostics},
                    "changes": changes,
                }),
                Status::Blocked,
            ),
            None,
        );
    }
    let mut report = json!({
        "ok": true,
        "applied": !dry_run,
        "dry_run": dry_run,
        "version": patched.get("version"),
        "before": {"score": before.score, "diagnostics": before.diagnostics},
        "after": {"score": after.score, "diagnostics": after.diagnostics,
                  "pages": after.compiled.layout.pages},
        "changes": changes,
        "duration_ms": started.elapsed().as_millis() as u64,
    });
    if degraded || new_error {
        report["warning"] =
            json!("patch appliqué en mode permissif malgré la dégradation du score");
    }
    (outcome(report, Status::Ok), Some(patched))
}

/// Export gardé PDF/DOCX. `out_dir` présent : fichiers écrits, chemins
/// renvoyés (CLI, MCP). Absent : contenus base64 bornés (API HTTP,
/// aucun écrit serveur).
pub fn export(
    document: &Value,
    root: &Path,
    formats: &[String],
    force: bool,
    out_dir: Option<&Path>,
) -> Outcome {
    let started = Instant::now();
    for format in formats {
        if !matches!(format.as_str(), "pdf" | "docx") {
            return invalid_error(format!("format d'export inconnu « {format} » (pdf, docx)."));
        }
    }
    if formats.is_empty() {
        return invalid_error("aucun format d'export demandé (pdf, docx).".into());
    }
    let audited = match audit_value(document, root) {
        AuditResult::Invalid(errors) => {
            return outcome(
                json!({"ok": false, "blocked": true, "reason": "document_invalide",
                       "validation_errors": errors}),
                Status::Invalid,
            )
        }
        AuditResult::Engine(e) => return engine_error(e),
        AuditResult::Audited(audited) => audited,
    };
    if audited.has_error() && !force {
        return outcome(
            json!({
                "ok": false, "blocked": true, "reason": "diagnostics_bloquants",
                "message": "Export refusé : corrigez les diagnostics ou utilisez --force.",
                "diagnostics": audited.diagnostics, "score": audited.score,
            }),
            Status::Blocked,
        );
    }
    if let Some(dir) = out_dir {
        if let Err(e) = std::fs::create_dir_all(dir) {
            return engine_error(format!("création de {} : {e}", dir.display()));
        }
    }
    let mut files = Vec::new();
    for format in formats {
        let bytes = match format.as_str() {
            "pdf" => match audited.compiled.pdf() {
                Ok(bytes) => bytes,
                Err(e) => return engine_error(e),
            },
            _ => {
                // Pages de la mise en page auditée : pré-remplissage du
                // sommaire DOCX (Word régénère le champ à l'ouverture).
                let block_pages: std::collections::BTreeMap<String, usize> = audited
                    .compiled
                    .layout
                    .blocks
                    .iter()
                    .filter_map(|(id, fragments)| fragments.first().map(|f| (id.clone(), f.page)))
                    .collect();
                match pagette_export_docx::export_docx(&audited.document, root, &block_pages) {
                    Ok(bytes) => bytes,
                    Err(e) => return engine_error(e),
                }
            }
        };
        let name = format!("{}.{}", audited.document.id, format);
        match out_dir {
            Some(dir) => {
                let file = dir.join(&name);
                if let Err(e) = std::fs::write(&file, &bytes) {
                    return engine_error(format!("écriture de {} : {e}", file.display()));
                }
                files.push(json!(file.display().to_string()));
            }
            None => files.push(json!({
                "name": name,
                "format": format,
                "bytes": bytes.len(),
                "content_base64": base64_encode(&bytes),
            })),
        }
    }
    outcome(
        json!({
            "ok": true, "files": files, "score": audited.score,
            "pages": audited.compiled.layout.pages,
            "duration_ms": started.elapsed().as_millis() as u64,
        }),
        Status::Ok,
    )
}

pub fn preview(
    document: &Value,
    root: &Path,
    pages_spec: Option<&str>,
    dpi: f64,
    out_dir: Option<&Path>,
) -> Outcome {
    let audited = match audit_value(document, root) {
        AuditResult::Invalid(errors) => {
            return outcome(invalid_payload(&errors, Instant::now()), Status::Invalid)
        }
        AuditResult::Engine(e) => return engine_error(e),
        AuditResult::Audited(audited) => audited,
    };
    let total = audited.compiled.layout.pages;
    let pages = match parse_pages(pages_spec, total) {
        Ok(pages) => pages,
        Err(e) => return invalid_error(e),
    };
    if !(36.0..=600.0).contains(&dpi) {
        return invalid_error("dpi hors limites (36 à 600).".into());
    }
    if let Some(dir) = out_dir {
        if let Err(e) = std::fs::create_dir_all(dir) {
            return engine_error(format!("création de {} : {e}", dir.display()));
        }
    }
    let rendered = match audited.compiled.png_pages(&pages, dpi) {
        Ok(rendered) => rendered,
        Err(e) => return engine_error(e),
    };
    let mut files = Vec::new();
    for (page, png) in rendered {
        let name = format!("{}-page-{}.png", audited.document.id, page);
        match out_dir {
            Some(dir) => {
                let file = dir.join(&name);
                if let Err(e) = std::fs::write(&file, &png) {
                    return engine_error(format!("écriture de {} : {e}", file.display()));
                }
                files.push(json!(file.display().to_string()));
            }
            None => files.push(json!({
                "name": name,
                "page": page,
                "bytes": png.len(),
                "content_base64": base64_encode(&png),
            })),
        }
    }
    outcome(
        json!({"ok": true, "files": files, "pages": total}),
        Status::Ok,
    )
}

fn parse_pages(spec: Option<&str>, total: usize) -> Result<Vec<usize>, String> {
    let Some(spec) = spec else {
        return Ok((1..=total).collect());
    };
    let mut pages = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if let Some((from, to)) = part.split_once('-') {
            let from: usize = from
                .parse()
                .map_err(|_| "pages : format « 1-3 » attendu.")?;
            let to: usize = to.parse().map_err(|_| "pages : format « 1-3 » attendu.")?;
            if to < from || to - from > 500 {
                return Err("pages : plage invalide ou trop grande.".into());
            }
            pages.extend(from..=to);
        } else {
            pages.push(part.parse().map_err(|_| "pages : numéro attendu.")?);
        }
    }
    if pages.iter().any(|p| *p == 0 || *p > total) {
        return Err(format!("pages hors limites (document de {total} pages)."));
    }
    Ok(pages)
}

pub fn inspect(document: &Value, root: &Path) -> Outcome {
    let errors = validate_value(document);
    if !errors.is_empty() {
        return outcome(
            json!({"ok": false, "validation_errors": errors}),
            Status::Invalid,
        );
    }
    let document = match parse_document(document) {
        Ok(document) => document,
        Err(e) => return engine_error(e),
    };
    let resolved = pagette_core::fields::resolve_document(
        &document,
        &pagette_core::fields::ResolveOptions::default(),
    );
    let field_issues = resolved.issues.clone();
    let document = resolved.document;
    let compiled = match pagette_backend_typst::compile(&document, root) {
        Ok(compiled) => compiled,
        Err(e) => return engine_error(e),
    };
    let blocks: Vec<Value> = document
        .iter_blocks()
        .iter()
        .map(|b| {
            json!({
                "id": b.id,
                "type": b.kind.type_name(),
                "fragments": compiled.layout.blocks.get(&b.id),
            })
        })
        .collect();
    outcome(
        json!({
            "ok": true,
            "document": document.id,
            "title": document.metadata.title,
            "theme": document.theme.resolve().name,
            "pages": compiled.layout.pages,
            "blocks": blocks,
            // Zones de notes de bas de page mesurées (M4.7).
            "notes": compiled.layout.notes,
            // Variables déclarées et erreurs de champs (M4.8).
            "variables": document.variables,
            "values": document.values,
            "field_issues": field_issues,
            "warnings": compiled.warnings,
        }),
        Status::Ok,
    )
}

pub fn schema(summary: bool) -> Outcome {
    if summary {
        return outcome(
            json!({
                "schema": pagette_core::SCHEMA_ID,
                "block_types": pagette_core::validate::BLOCK_TYPES,
                "themes": THEME_NAMES,
                "diagnostic_codes": pagette_core::DIAGNOSTIC_CODES,
                "operations": pagette_core::PATCH_OPERATIONS,
                "variable_types": pagette_core::fields::variable_types(),
                "field_kinds": pagette_core::fields::field_kinds(),
                "field_locales": pagette_core::model::FIELD_LOCALES,
                "note": "Catalogue de diagnostics complet : pagette diagnostics. Schéma complet : pagette schema.",
            }),
            Status::Ok,
        );
    }
    match serde_json::from_str(pagette_core::SCHEMA_JSON) {
        Ok(schema) => outcome(schema, Status::Ok),
        Err(e) => engine_error(format!("schéma embarqué illisible : {e}")),
    }
}

pub fn diagnostics_catalogue() -> Outcome {
    outcome(
        json!({
            "ok": true,
            "schema": pagette_core::SCHEMA_ID,
            "score_rule": "100 - 25 par erreur - 5 par avertissement, plancher 0 ; export bloqué tant qu'une erreur subsiste",
            "diagnostics": pagette_core::DIAGNOSTIC_CATALOGUE,
        }),
        Status::Ok,
    )
}

pub fn themes() -> Value {
    json!({"ok": true, "themes": THEME_NAMES})
}

pub fn doctor() -> Outcome {
    outcome(
        json!({
            "ok": true,
            "engine": "pagette",
            "version": VERSION,
            "schema": pagette_core::SCHEMA_ID,
            "backend": format!("Typst {} en bibliothèque, géométrie par Span source", pagette_backend_typst::TYPST_VERSION),
            "interfaces": ["cli", "mcp (stdio)", "api http (serve)"],
            "themes": THEME_NAMES,
            "fonts_embedded": pagette_backend_typst::embedded_font_families(),
            "diagnostic_codes": pagette_core::DIAGNOSTIC_CODES,
            "limits": {
                "max_blocks": pagette_core::validate::MAX_BLOCKS,
                "max_json_bytes": pagette_core::validate::MAX_JSON_BYTES,
                "max_records": pagette_core::fields::MAX_RECORDS,
                "max_records_bytes": pagette_core::fields::MAX_RECORDS_BYTES,
                "max_csv_bytes": pagette_core::fields::MAX_CSV_BYTES,
                "max_record_fields": pagette_core::fields::MAX_RECORD_FIELDS,
                "max_value_chars": pagette_core::fields::MAX_VALUE_CHARS,
            },
            "fields": "variables typées {{nom}}, champs page/date/titre/variable/merge_field/if, publipostage merge JSON/CSV (M4.8)",
            "not_yet_implemented": [
                "MCP Streamable HTTP (stdio seulement en v0.1)",
                "TLS intégré à l'API (reverse proxy attendu)",
                "ouverture Word réel non vérifiée (LibreOffice vérifié M3)"
            ],
        }),
        Status::Ok,
    )
}

// ---------------------------------------------------------------- publipostage (M4.8)

/// Source d'enregistrements de publipostage.
pub enum RecordsInput {
    Json(Value),
    Csv(String),
}

pub struct MergeOptions {
    /// separate (un document par enregistrement) ou combined (un
    /// document multi-sections, enregistrements défectueux exclus).
    pub mode: String,
    pub formats: Vec<String>,
    pub force: bool,
    /// Instant figé ISO pour les champs date/heure (reproductibilité).
    pub now: Option<String>,
    pub delimiter: Option<char>,
}

impl Default for MergeOptions {
    fn default() -> Self {
        Self {
            mode: "separate".into(),
            formats: vec!["pdf".into(), "docx".into()],
            force: false,
            now: None,
            delimiter: None,
        }
    }
}

/// Charge un fichier d'enregistrements borné (JSON ou CSV détecté par
/// extension, sinon par le premier caractère significatif).
pub fn load_records_file(path: &Path) -> Result<RecordsInput, String> {
    let meta =
        std::fs::metadata(path).map_err(|_| format!("fichier introuvable : {}", path.display()))?;
    if meta.len() as usize > pagette_core::fields::MAX_RECORDS_BYTES {
        return Err(format!(
            "enregistrements trop volumineux : {} octets (maximum {}).",
            meta.len(),
            pagette_core::fields::MAX_RECORDS_BYTES
        ));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("lecture impossible {} : {e}", path.display()))?;
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_json = match extension.as_str() {
        "json" => true,
        "csv" | "tsv" => false,
        _ => matches!(text.trim_start().chars().next(), Some('[') | Some('{')),
    };
    if is_json {
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| format!("JSON invalide dans {} : {e}", path.display()))?;
        Ok(RecordsInput::Json(value))
    } else {
        Ok(RecordsInput::Csv(text))
    }
}

fn slugify(text: &str) -> String {
    let mut slug = String::new();
    for ch in text.chars() {
        let mapped = match ch {
            'à' | 'á' | 'â' | 'ä' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        };
        if mapped.is_ascii_alphanumeric() {
            slug.push(mapped.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').chars().take(48).collect()
}

struct RecordOutcome {
    report: Value,
    ok: bool,
    resolved: Option<Document>,
}

/// Publipostage : un modèle + N enregistrements JSON/CSV → N documents
/// (separate) ou un document multi-sections (combined). Export gardé
/// par enregistrement : un enregistrement défectueux (variable
/// manquante, type incorrect, diagnostic erreur) est rapporté et non
/// exporté (exclu en combined), les autres passent. `force` exporte
/// malgré les diagnostics, jamais malgré une validation invalide.
pub fn merge(
    document: &Value,
    records: RecordsInput,
    root: &Path,
    options: &MergeOptions,
    out_dir: Option<&Path>,
) -> Outcome {
    let started = Instant::now();
    if !matches!(options.mode.as_str(), "separate" | "combined") {
        return invalid_error(format!(
            "mode de publipostage inconnu « {} » (separate, combined).",
            options.mode
        ));
    }
    for format in &options.formats {
        if !matches!(format.as_str(), "pdf" | "docx" | "json") {
            return invalid_error(format!(
                "format d'export inconnu « {format} » (pdf, docx, json)."
            ));
        }
    }
    if options.formats.is_empty() {
        return invalid_error("aucun format d'export demandé (pdf, docx, json).".into());
    }
    let now = match &options.now {
        Some(text) => match pagette_core::fields::parse_datetime(text) {
            Some(dt) => Some(dt),
            None => {
                return invalid_error(format!(
                    "instant « now » invalide « {text} » (ISO attendu, ex. 2026-12-20T14:30:00)."
                ))
            }
        },
        None => None,
    };
    let template_errors = validate_value(document);
    if !template_errors.is_empty() {
        return outcome(
            json!({"ok": false, "blocked": true, "reason": "modele_invalide",
                   "validation_errors": template_errors}),
            Status::Invalid,
        );
    }
    let template = match parse_document(document) {
        Ok(template) => template,
        Err(e) => return engine_error(e),
    };
    let defs = pagette_core::fields::variable_defs(&template);
    // Enregistrements typés ; erreurs de conversion CSV par enregistrement.
    let mut typed_records: Vec<(std::collections::BTreeMap<String, Value>, Vec<Value>)> =
        Vec::new();
    match records {
        RecordsInput::Json(value) => match pagette_core::fields::parse_records_json(&value) {
            Ok(list) => {
                for record in list {
                    typed_records.push((record, Vec::new()));
                }
            }
            Err(e) => return invalid_error(e),
        },
        RecordsInput::Csv(text) => {
            let raw_records =
                match pagette_core::fields::parse_records_csv(&text, options.delimiter) {
                    Ok(list) => list,
                    Err(e) => return invalid_error(e),
                };
            for (index, raw) in raw_records.into_iter().enumerate() {
                let mut record = std::collections::BTreeMap::new();
                let mut errors = Vec::new();
                for (name, cell) in raw {
                    match pagette_core::fields::coerce_csv_value(defs.get(&name).copied(), &cell) {
                        Ok(value) => {
                            record.insert(name, value);
                        }
                        Err(message) => {
                            errors.push(json!({
                                "variable": name,
                                "reason": "type_mismatch",
                                "path": format!("records[{}].{name}", index + 1),
                                "message": format!("Enregistrement {}, « {name} » : {message}.", index + 1),
                            }));
                            record.insert(name, json!(cell));
                        }
                    }
                }
                typed_records.push((record, errors));
            }
        }
    }
    let total = typed_records.len();
    if let Some(dir) = out_dir {
        if let Err(e) = std::fs::create_dir_all(dir) {
            return engine_error(format!("création de {} : {e}", dir.display()));
        }
    }
    let mut used_ids: std::collections::HashSet<String> = Default::default();
    let mut outcomes: Vec<RecordOutcome> = Vec::new();
    for (index, (record, coercion_errors)) in typed_records.into_iter().enumerate() {
        let number = index + 1;
        let name = ["_name", "id"]
            .iter()
            .find_map(|key| record.get(*key))
            .and_then(|v| match v {
                Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .unwrap_or_else(|| format!("record-{number:03}"));
        let slug = {
            let slug = slugify(&name);
            if slug.is_empty() {
                format!("record-{number:03}")
            } else {
                slug
            }
        };
        let mut document_id = format!("{}-{slug}", template.id);
        let mut suffix = 2;
        while !used_ids.insert(document_id.clone()) {
            document_id = format!("{}-{slug}-{suffix}", template.id);
            suffix += 1;
        }
        let unknown_fields: Vec<String> = record
            .keys()
            .filter(|key| {
                !defs.contains_key(*key)
                    && !matches!(key.as_str(), "_name")
                    && !(key.as_str() == "id" && !defs.contains_key("id"))
            })
            .cloned()
            .collect();
        // Document de l'enregistrement : seules les valeurs de
        // l'enregistrement comptent, complétées par les défauts des
        // déclarations. Les `values` du modèle servent à son audit
        // autonome et ne doivent jamais fuiter dans un enregistrement
        // (une requise absente doit rester une erreur localisée).
        let mut values = std::collections::BTreeMap::new();
        for (key, value) in &record {
            if key == "_name" || (key == "id" && !defs.contains_key("id")) {
                continue;
            }
            values.insert(key.clone(), value.clone());
        }
        let mut record_value = document.clone();
        record_value["id"] = json!(document_id);
        record_value["values"] = json!(values);
        let validation_errors = validate_value(&record_value);
        let mut report = json!({
            "index": number,
            "name": name,
            "document_id": document_id,
            "unknown_fields": unknown_fields,
            "field_issues": coercion_errors,
            "validation_errors": validation_errors,
            "diagnostics": [],
            "score": 0,
            "pages": 0,
            "files": [],
        });
        if !validation_errors.is_empty() || !coercion_errors.is_empty() {
            report["ok"] = json!(false);
            report["exported"] = json!(false);
            report["included"] = json!(false);
            outcomes.push(RecordOutcome {
                report,
                ok: false,
                resolved: None,
            });
            continue;
        }
        let record_document = match parse_document(&record_value) {
            Ok(doc) => doc,
            Err(e) => {
                report["ok"] = json!(false);
                report["exported"] = json!(false);
                report["included"] = json!(false);
                report["error"] = json!(e);
                outcomes.push(RecordOutcome {
                    report,
                    ok: false,
                    resolved: None,
                });
                continue;
            }
        };
        let resolved = pagette_core::fields::resolve_document(
            &record_document,
            &pagette_core::fields::ResolveOptions {
                mode: pagette_core::fields::FieldMode::Resolved,
                now,
                record_number: Some(number),
                record_count: Some(total),
            },
        );
        let compiled = match pagette_backend_typst::compile(&resolved.document, root) {
            Ok(compiled) => compiled,
            Err(e) => {
                report["ok"] = json!(false);
                report["exported"] = json!(false);
                report["included"] = json!(false);
                report["error"] = json!(e);
                report["field_issues"] = json!(resolved.issues);
                outcomes.push(RecordOutcome {
                    report,
                    ok: false,
                    resolved: None,
                });
                continue;
            }
        };
        let mut diagnostics = core_audit(&resolved.document, &compiled.layout);
        // Les issues de résolution priment : l'audit du document résolu
        // peut re-signaler les requises, on fusionne sans doublon.
        let mut field_diagnostics =
            pagette_core::audit::field_diagnostics(&resolved.issues, &compiled.layout);
        diagnostics.retain(|d| d.code != "VARIABLE_UNRESOLVED");
        field_diagnostics.append(&mut diagnostics);
        let diagnostics = field_diagnostics;
        let score = score(&diagnostics);
        let has_error = diagnostics.iter().any(|d| d.severity == "error");
        report["diagnostics"] = json!(diagnostics);
        report["field_issues"] = json!(resolved.issues);
        report["score"] = json!(score);
        report["pages"] = json!(compiled.layout.pages);
        report["values"] = json!(resolved.values);
        let ok = !has_error;
        report["ok"] = json!(ok);
        let mut exported = false;
        if options.mode == "separate" && (ok || options.force) {
            match write_merged_files(
                &resolved.document,
                &compiled,
                root,
                &options.formats,
                out_dir,
            ) {
                Ok(files) => {
                    report["files"] = json!(files);
                    exported = true;
                }
                Err(e) => return engine_error(e),
            }
        }
        report["exported"] = json!(exported);
        report["included"] = json!(options.mode == "combined" && (ok || options.force));
        outcomes.push(RecordOutcome {
            report,
            ok,
            resolved: Some(resolved.document),
        });
    }

    let records_ok = outcomes.iter().filter(|o| o.ok).count();
    let mut payload = json!({
        "ok": records_ok == total,
        "mode": options.mode,
        "template": template.id,
        "records_total": total,
        "records_ok": records_ok,
        "records": outcomes.iter().map(|o| o.report.clone()).collect::<Vec<_>>(),
        "duration_ms": started.elapsed().as_millis() as u64,
    });
    if options.mode == "separate" {
        let exported = outcomes
            .iter()
            .filter(|o| o.report["exported"].as_bool().unwrap_or(false))
            .count();
        payload["records_exported"] = json!(exported);
        return outcome(
            payload,
            if records_ok == total {
                Status::Ok
            } else {
                Status::Blocked
            },
        );
    }
    // Mode combined : document multi-sections des enregistrements
    // inclus (défectueux exclus sauf force), audité et exporté gardé.
    let included: Vec<&RecordOutcome> = outcomes
        .iter()
        .filter(|o| o.report["included"].as_bool().unwrap_or(false))
        .collect();
    payload["records_included"] = json!(included.len());
    if included.is_empty() {
        payload["ok"] = json!(false);
        payload["combined"] = json!(null);
        return outcome(payload, Status::Blocked);
    }
    let combined = build_combined_document(&template, &included);
    let combined_value = serde_json::to_value(&combined).unwrap_or(Value::Null);
    let combined_errors = validate_value(&combined_value);
    if !combined_errors.is_empty() {
        payload["ok"] = json!(false);
        payload["combined"] = json!({
            "ok": false, "exported": false,
            "validation_errors": combined_errors,
        });
        return outcome(payload, Status::Blocked);
    }
    let compiled = match pagette_backend_typst::compile(&combined, root) {
        Ok(compiled) => compiled,
        Err(e) => return engine_error(e),
    };
    let diagnostics = core_audit(&combined, &compiled.layout);
    let combined_score = score(&diagnostics);
    let combined_has_error = diagnostics.iter().any(|d| d.severity == "error");
    let mut files: Vec<Value> = Vec::new();
    let mut exported = false;
    if !combined_has_error || options.force {
        match write_merged_files(&combined, &compiled, root, &options.formats, out_dir) {
            Ok(written) => {
                files = written;
                exported = true;
            }
            Err(e) => return engine_error(e),
        }
    }
    payload["combined"] = json!({
        "ok": !combined_has_error,
        "exported": exported,
        "document_id": combined.id,
        "score": combined_score,
        "pages": compiled.layout.pages,
        "diagnostics": diagnostics,
        "files": files,
    });
    payload["ok"] = json!(records_ok == total && !combined_has_error);
    outcome(
        payload,
        if records_ok == total && !combined_has_error {
            Status::Ok
        } else {
            Status::Blocked
        },
    )
}

/// Écrit (ou renvoie en base64/inline) les fichiers d'un document fusionné.
fn write_merged_files(
    document: &Document,
    compiled: &pagette_backend_typst::Compiled,
    root: &Path,
    formats: &[String],
    out_dir: Option<&Path>,
) -> Result<Vec<Value>, String> {
    let mut files = Vec::new();
    for format in formats {
        let name = format!("{}.{}", document.id, format);
        if format == "json" {
            let value = serde_json::to_value(document).unwrap_or(Value::Null);
            match out_dir {
                Some(dir) => {
                    let file = dir.join(&name);
                    write_json_file(&file, &value)?;
                    files.push(json!(file.display().to_string()));
                }
                None => files.push(json!({
                    "name": name, "format": "json", "document": value,
                })),
            }
            continue;
        }
        let bytes = if format == "pdf" {
            compiled.pdf()?
        } else {
            let block_pages: std::collections::BTreeMap<String, usize> = compiled
                .layout
                .blocks
                .iter()
                .filter_map(|(id, fragments)| fragments.first().map(|f| (id.clone(), f.page)))
                .collect();
            pagette_export_docx::export_docx(document, root, &block_pages)?
        };
        match out_dir {
            Some(dir) => {
                let file = dir.join(&name);
                std::fs::write(&file, &bytes)
                    .map_err(|e| format!("écriture de {} : {e}", file.display()))?;
                files.push(json!(file.display().to_string()));
            }
            None => files.push(json!({
                "name": name,
                "format": format,
                "bytes": bytes.len(),
                "content_base64": base64_encode(&bytes),
            })),
        }
    }
    Ok(files)
}

/// Assemble le document combiné : sections de chaque enregistrement,
/// identifiants suffixés et références internes remappées, saut de
/// page entre enregistrements. Variables retirées (déjà résolues).
fn build_combined_document(template: &Document, included: &[&RecordOutcome]) -> Document {
    let mut combined = template.clone();
    combined.id = format!("{}-fusion", template.id);
    combined.variables = Vec::new();
    combined.values = Default::default();
    if let Some(first) = included.first().and_then(|o| o.resolved.as_ref()) {
        combined.metadata = first.metadata.clone();
    }
    combined.sections = Vec::new();
    for (position, outcome) in included.iter().enumerate() {
        let Some(resolved) = &outcome.resolved else {
            continue;
        };
        let record_number = outcome.report["index"].as_u64().unwrap_or(0);
        let suffix = format!("-r{record_number}");
        for (section_index, section) in resolved.sections.iter().enumerate() {
            let mut section = section.clone();
            section.id = format!("{}{suffix}", section.id);
            let mut value = serde_json::to_value(&section).unwrap_or(Value::Null);
            remap_references(&mut value, &suffix);
            if position > 0 && section_index == 0 {
                if let Some(blocks) = value.get_mut("blocks").and_then(Value::as_array_mut) {
                    blocks.insert(
                        0,
                        json!({"id": format!("saut{suffix}"), "type": "page_break"}),
                    );
                }
            }
            if let Ok(section) = serde_json::from_value(value) {
                combined.sections.push(section);
            }
        }
    }
    combined
}

/// Suffixe les identifiants de blocs/sections et remappe les
/// références internes (liens #…, renvois, reprises de liste, entrées
/// de sommaire) dans un sous-arbre JSON de section.
fn remap_references(value: &mut Value, suffix: &str) {
    // Collecte d'abord les identifiants de blocs de la section.
    fn collect(value: &Value, ids: &mut std::collections::HashSet<String>) {
        match value {
            Value::Object(map) => {
                if map.contains_key("type") {
                    if let Some(id) = map.get("id").and_then(Value::as_str) {
                        ids.insert(id.to_string());
                    }
                }
                for child in map.values() {
                    collect(child, ids);
                }
            }
            Value::Array(items) => {
                for item in items {
                    collect(item, ids);
                }
            }
            _ => {}
        }
    }
    let mut ids = std::collections::HashSet::new();
    collect(value, &mut ids);
    fn rewrite(value: &mut Value, ids: &std::collections::HashSet<String>, suffix: &str) {
        match value {
            Value::Object(map) => {
                let is_block = map.contains_key("type");
                for (key, child) in map.iter_mut() {
                    match key.as_str() {
                        "id" if is_block => {
                            if let Some(id) = child.as_str() {
                                *child = json!(format!("{id}{suffix}"));
                            }
                        }
                        "link" => {
                            if let Some(target) = child.as_str().and_then(|l| l.strip_prefix('#')) {
                                if ids.contains(target) {
                                    *child = json!(format!("#{target}{suffix}"));
                                }
                            }
                        }
                        "target" | "continue_from" | "block" => {
                            if let Some(target) = child.as_str() {
                                if ids.contains(target) {
                                    *child = json!(format!("{target}{suffix}"));
                                }
                            }
                        }
                        _ => rewrite(child, ids, suffix),
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    rewrite(item, ids, suffix);
                }
            }
            _ => {}
        }
    }
    rewrite(value, &ids, suffix);
}

/// Base64 standard, sans dépendance (exports API/MCP bornés par les
/// budgets du modèle).
pub fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confinement_refuse_sorties() {
        let root = std::env::temp_dir();
        assert!(resolve_in_root(&root, "../etc/passwd").is_err());
        assert!(resolve_in_root(&root, "/etc/passwd").is_err());
        assert!(resolve_in_root(&root, "a/../../b").is_err());
        assert!(resolve_in_root(&root, "a/b.json").is_ok());
        assert!(resolve_in_root(&root, "a/../b.json").is_ok());
    }

    fn template_merge() -> Value {
        json!({
            "schema": "pagette/0.1", "id": "modele",
            "metadata": {"title": "Pour {{client}}", "lang": "fr"},
            "variables": [
                {"name": "client", "type": "text", "required": true},
                {"name": "montant", "type": "currency", "currency": "XOF", "required": true}
            ],
            "sections": [{"id": "main", "blocks": [
                {"id": "p", "type": "paragraph",
                 "runs": [{"text": "{{client}} doit {{montant}}."}]}
            ]}]
        })
    }

    #[test]
    fn merge_rapport_par_enregistrement() {
        let root = std::env::temp_dir();
        let outcome = merge(
            &template_merge(),
            RecordsInput::Json(json!([
                {"id": "a", "client": "Aïcha", "montant": 15000},
                {"id": "b", "montant": 1000},
                {"id": "c", "client": "Marc", "montant": "cher"}
            ])),
            &root,
            &MergeOptions {
                formats: vec!["json".into()],
                ..Default::default()
            },
            None,
        );
        assert_eq!(outcome.status, Status::Blocked);
        assert_eq!(outcome.payload["records_ok"], 1);
        assert_eq!(outcome.payload["records_exported"], 1);
        let records = outcome.payload["records"].as_array().unwrap();
        assert_eq!(records[0]["files"][0]["document"]["id"], "modele-a");
        assert_eq!(records[1]["exported"], false);
        assert_eq!(
            records[2]["validation_errors"][0]["path"],
            "$.values.montant"
        );
    }

    #[test]
    fn merge_combined_et_limites() {
        let root = std::env::temp_dir();
        let outcome = merge(
            &template_merge(),
            RecordsInput::Csv("id;client;montant\na;Aïcha;15 000 FCFA\nb;Marc;2 000\n".into()),
            &root,
            &MergeOptions {
                mode: "combined".into(),
                formats: vec!["json".into()],
                ..Default::default()
            },
            None,
        );
        assert_eq!(outcome.status, Status::Ok, "{}", outcome.payload);
        assert_eq!(outcome.payload["records_included"], 2);
        let document = &outcome.payload["combined"]["files"][0]["document"];
        assert_eq!(document["id"], "modele-fusion");
        assert!(document.get("variables").is_none());
        // Limite d'enregistrements.
        let many: Vec<Value> = (0..201)
            .map(|_| json!({"client": "X", "montant": 1}))
            .collect();
        let outcome = merge(
            &template_merge(),
            RecordsInput::Json(Value::Array(many)),
            &root,
            &MergeOptions::default(),
            None,
        );
        assert_eq!(outcome.status, Status::Invalid);
    }

    #[test]
    fn base64_vecteurs() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }
}
