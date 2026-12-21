//! Adaptateur CLI de pagette : contrat JSON stable, codes de sortie
//! 0 ok / 2 diagnostics bloquants / 3 entrée invalide / 4 erreur moteur
//! (spec §9.1). Aucune logique métier ici : tout passe par
//! `pagette-service`, partagé avec MCP et l'API HTTP.
use std::path::{Path, PathBuf};

use pagette_service::{Outcome, Status};
use serde_json::{json, Value};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const HELP: &str = "\
pagette — moteur documentaire headless pour agents IA

Usage :
  pagette init <fichier.json> [--theme rapport|lettre|cours] [--title \"…\"]
  pagette validate <document.json>
  pagette audit <document.json> [--root <dossier>]
  pagette fix <document.json> --safe [--out <fichier>] [--in-place] [--dry-run]
  pagette apply <document.json> <patch.json> [--dry-run] [--permissive] [--out <fichier>] [--in-place]
  pagette export <document.json> [--to pdf,docx] [--out <dossier>] [--force] [--root <dossier>]
  pagette merge <modele.json> <enregistrements.json|csv> [--mode separate|combined]
                [--to pdf,docx,json] [--out <dossier>] [--force] [--root <dossier>]
                [--delimiter ;] [--now 2026-12-20T14:30:00]   publipostage gardé par enregistrement
  pagette preview <document.json> [--pages 1-3] [--out <dossier>] [--dpi 150]
  pagette inspect <document.json>
  pagette schema [--summary]
  pagette diagnostics
  pagette doctor
  pagette mcp [--root <dossier>]        serveur MCP stdio (outils document_*)
  pagette serve [--host 127.0.0.1] [--port 8787] [--root <dossier>]
                API HTTP /v1 (jeton : variable PAGETTE_API_TOKEN)

Sortie JSON sur stdout (--format text pour un résumé humain).
Codes de sortie : 0 ok, 2 diagnostics bloquants, 3 entrée invalide, 4 erreur moteur.
";

struct CliError {
    message: String,
    code: i32,
}

fn err(message: impl Into<String>, code: i32) -> CliError {
    CliError {
        message: message.into(),
        code,
    }
}

#[derive(Default)]
struct Args {
    positional: Vec<String>,
    flags: std::collections::HashMap<String, Option<String>>,
}

impl Args {
    fn parse(rest: &[String]) -> Result<Args, CliError> {
        let mut args = Args::default();
        let mut i = 0;
        while i < rest.len() {
            let arg = &rest[i];
            if let Some(flag) = arg.strip_prefix("--") {
                if let Some((name, value)) = flag.split_once('=') {
                    args.flags.insert(name.to_string(), Some(value.to_string()));
                } else if matches!(
                    flag,
                    "safe" | "force" | "in-place" | "dry-run" | "permissive" | "summary" | "help"
                ) {
                    args.flags.insert(flag.to_string(), None);
                } else {
                    let value = rest
                        .get(i + 1)
                        .ok_or_else(|| err(format!("option --{flag} : valeur requise."), 3))?;
                    args.flags.insert(flag.to_string(), Some(value.clone()));
                    i += 1;
                }
            } else {
                args.positional.push(arg.clone());
            }
            i += 1;
        }
        Ok(args)
    }
    fn has(&self, name: &str) -> bool {
        self.flags.contains_key(name)
    }
    fn get(&self, name: &str) -> Option<&str> {
        self.flags.get(name).and_then(|v| v.as_deref())
    }
    fn file(&self, index: usize, what: &str) -> Result<PathBuf, CliError> {
        self.positional
            .get(index)
            .map(PathBuf::from)
            .ok_or_else(|| err(format!("{what} requis. Voir pagette --help."), 3))
    }
}

pub fn run(argv: &[String]) -> i32 {
    let Some(command) = argv.first().map(|s| s.as_str()) else {
        eprint!("{HELP}");
        return 3;
    };
    if matches!(command, "--help" | "-h" | "help") {
        print!("{HELP}");
        return 0;
    }
    if matches!(command, "--version" | "-V" | "version") {
        println!("pagette {VERSION}");
        return 0;
    }
    let args = match Args::parse(&argv[1..]) {
        Ok(args) => args,
        Err(e) => return emit_error(&e),
    };
    if args.has("help") {
        print!("{HELP}");
        return 0;
    }
    let result = match command {
        "init" => cmd_init(&args),
        "validate" => cmd_validate(&args),
        "audit" => cmd_audit(&args),
        "fix" => cmd_fix(&args),
        "apply" => cmd_apply(&args),
        "export" => cmd_export(&args),
        "merge" => cmd_merge(&args),
        "preview" => cmd_preview(&args),
        "inspect" => cmd_inspect(&args),
        "schema" => Ok(pagette_service::schema(args.has("summary"))),
        "diagnostics" => Ok(pagette_service::diagnostics_catalogue()),
        "doctor" => Ok(pagette_service::doctor()),
        other => Err(err(
            format!("commande inconnue « {other} ». Voir pagette --help."),
            3,
        )),
    };
    match result {
        Ok(outcome) => {
            emit(&args, &outcome.payload);
            outcome.status.cli_code()
        }
        Err(e) => emit_error(&e),
    }
}

fn emit(args: &Args, payload: &Value) {
    if args.get("format") == Some("text") {
        println!("{}", text_summary(payload));
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(payload).unwrap_or_default()
        );
    }
}

fn emit_error(e: &CliError) -> i32 {
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"ok": false, "error": e.message})).unwrap_or_default()
    );
    e.code
}

fn text_summary(payload: &Value) -> String {
    let mut lines = Vec::new();
    if let Some(score) = payload.get("score") {
        lines.push(format!("score qualité : {score}"));
    }
    if let Some(pages) = payload.get("pages") {
        lines.push(format!("pages : {pages}"));
    }
    if let Some(diagnostics) = payload.get("diagnostics").and_then(Value::as_array) {
        if diagnostics.is_empty() {
            lines.push("aucun diagnostic".into());
        }
        for d in diagnostics {
            lines.push(format!(
                "[{}] {}",
                d.get("code").and_then(Value::as_str).unwrap_or("?"),
                d.get("message").and_then(Value::as_str).unwrap_or("")
            ));
        }
    }
    if let Some(errors) = payload.get("validation_errors").and_then(Value::as_array) {
        for e in errors {
            lines.push(format!(
                "{} : {}",
                e.get("path").and_then(Value::as_str).unwrap_or("$"),
                e.get("message").and_then(Value::as_str).unwrap_or("")
            ));
        }
    }
    if let Some(records) = payload.get("records").and_then(Value::as_array) {
        for record in records {
            lines.push(format!(
                "enregistrement {} {} : {} (score {})",
                record.get("index").and_then(Value::as_u64).unwrap_or(0),
                record.get("name").and_then(Value::as_str).unwrap_or("?"),
                if record.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                    "ok"
                } else {
                    "bloqué"
                },
                record.get("score").and_then(Value::as_i64).unwrap_or(0)
            ));
        }
    }
    if lines.is_empty() {
        lines.push(serde_json::to_string_pretty(payload).unwrap_or_default());
    }
    lines.join("\n")
}

// ---------------------------------------------------------------- chargement

fn load_value(path: &Path) -> Result<Value, CliError> {
    pagette_service::load_json_file(path).map_err(|e| err(e, 3))
}

fn root_for(args: &Args, document_path: &Path) -> PathBuf {
    args.get("root")
        .map(PathBuf::from)
        .unwrap_or_else(|| pagette_backend_typst::default_root(document_path))
}

fn write_json(path: &Path, value: &Value) -> Result<(), CliError> {
    pagette_service::write_json_file(path, value).map_err(|e| err(e, 4))
}

// ---------------------------------------------------------------- commandes

fn cmd_init(args: &Args) -> Result<Outcome, CliError> {
    let path = args.file(0, "fichier de sortie")?;
    if path.exists() && !args.has("force") {
        return Err(err(
            format!(
                "{} existe déjà (utilisez --force pour écraser).",
                path.display()
            ),
            3,
        ));
    }
    let theme = args.get("theme").unwrap_or("rapport");
    let title = args.get("title").unwrap_or("Sans titre");
    let id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document")
        .to_string();
    let document =
        pagette_service::create_document(theme, title, &id, None).map_err(|e| err(e, 3))?;
    write_json(&path, &document)?;
    Ok(Outcome {
        payload: json!({"ok": true, "written": path.display().to_string(), "theme": theme}),
        status: Status::Ok,
    })
}

fn cmd_validate(args: &Args) -> Result<Outcome, CliError> {
    let path = args.file(0, "document")?;
    let value = load_value(&path)?;
    Ok(pagette_service::validate(&value))
}

fn cmd_audit(args: &Args) -> Result<Outcome, CliError> {
    let path = args.file(0, "document")?;
    let value = load_value(&path)?;
    Ok(pagette_service::audit(&value, &root_for(args, &path)))
}

fn cmd_fix(args: &Args) -> Result<Outcome, CliError> {
    if !args.has("safe") {
        return Err(err(
            "fix exige --safe (seules les corrections sûres sont automatiques).",
            3,
        ));
    }
    let path = args.file(0, "document")?;
    let value = load_value(&path)?;
    let (mut outcome, corrected) = pagette_service::fix(&value, &root_for(args, &path));
    if let Some(corrected) = corrected {
        if args.has("dry-run") {
            outcome.payload["dry_run"] = json!(true);
        } else {
            let out = if args.has("in-place") {
                path.clone()
            } else if let Some(out) = args.get("out") {
                PathBuf::from(out)
            } else {
                path.with_extension("fixed.json")
            };
            write_json(&out, &corrected)?;
            outcome.payload["written"] = json!(out.display().to_string());
        }
    }
    Ok(outcome)
}

fn cmd_apply(args: &Args) -> Result<Outcome, CliError> {
    let path = args.file(0, "document")?;
    let patch_path = args.file(1, "patch")?;
    let value = load_value(&path)?;
    let patch_value = load_value(&patch_path)?;
    let (mut outcome, patched) = pagette_service::apply_patch(
        &value,
        &patch_value,
        &root_for(args, &path),
        args.has("permissive"),
        args.has("dry-run"),
    );
    let dry_run = outcome
        .payload
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let (Some(patched), false) = (patched, dry_run) {
        let out = if args.has("in-place") {
            path.clone()
        } else if let Some(out) = args.get("out") {
            PathBuf::from(out)
        } else {
            path.clone()
        };
        write_json(&out, &patched)?;
        outcome.payload["written"] = json!(out.display().to_string());
    }
    Ok(outcome)
}

fn cmd_export(args: &Args) -> Result<Outcome, CliError> {
    let path = args.file(0, "document")?;
    let value = load_value(&path)?;
    let formats: Vec<String> = args
        .get("to")
        .unwrap_or("pdf,docx")
        .split(',')
        .map(|f| f.trim().to_ascii_lowercase())
        .filter(|f| !f.is_empty())
        .collect();
    let out_dir = PathBuf::from(args.get("out").unwrap_or("dist"));
    Ok(pagette_service::export(
        &value,
        &root_for(args, &path),
        &formats,
        args.has("force"),
        Some(&out_dir),
    ))
}

fn cmd_preview(args: &Args) -> Result<Outcome, CliError> {
    let path = args.file(0, "document")?;
    let value = load_value(&path)?;
    let dpi: f64 = args
        .get("dpi")
        .map(|d| d.parse().map_err(|_| err("dpi : nombre attendu.", 3)))
        .transpose()?
        .unwrap_or(150.0);
    let out_dir = PathBuf::from(args.get("out").unwrap_or("apercu"));
    Ok(pagette_service::preview(
        &value,
        &root_for(args, &path),
        args.get("pages"),
        dpi,
        Some(&out_dir),
    ))
}

fn cmd_inspect(args: &Args) -> Result<Outcome, CliError> {
    let path = args.file(0, "document")?;
    let value = load_value(&path)?;
    Ok(pagette_service::inspect(&value, &root_for(args, &path)))
}

fn cmd_merge(args: &Args) -> Result<Outcome, CliError> {
    let path = args.file(0, "modèle")?;
    let records_path = args.file(1, "enregistrements (JSON ou CSV)")?;
    let value = load_value(&path)?;
    let records = pagette_service::load_records_file(&records_path).map_err(|e| err(e, 3))?;
    let formats: Vec<String> = args
        .get("to")
        .unwrap_or("pdf,docx")
        .split(',')
        .map(|f| f.trim().to_ascii_lowercase())
        .filter(|f| !f.is_empty())
        .collect();
    let delimiter = match args.get("delimiter") {
        Some(";") => Some(';'),
        Some(",") => Some(','),
        Some("tab") | Some("\t") => Some('\t'),
        Some(other) => return Err(err(format!("délimiteur inconnu « {other} » (; , tab)."), 3)),
        None => None,
    };
    let out_dir = PathBuf::from(args.get("out").unwrap_or("dist/fusion"));
    Ok(pagette_service::merge(
        &value,
        records,
        &root_for(args, &path),
        &pagette_service::MergeOptions {
            mode: args.get("mode").unwrap_or("separate").to_string(),
            formats,
            force: args.has("force"),
            now: args.get("now").map(str::to_string),
            delimiter,
        },
        Some(&out_dir),
    ))
}
