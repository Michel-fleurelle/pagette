//! Patches transactionnels sur le document JSON (spec §7).
//! L'application travaille sur une copie : soit toutes les opérations
//! passent, soit le document d'origine est inchangé.
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub struct PatchError {
    pub message: String,
    pub operation_index: Option<usize>,
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.operation_index {
            Some(i) => write!(f, "opération {i} : {}", self.message),
            None => write!(f, "{}", self.message),
        }
    }
}

fn err(message: impl Into<String>) -> PatchError {
    PatchError {
        message: message.into(),
        operation_index: None,
    }
}

/// Segment de chemin JSON vers un bloc (M4.6 : les blocs de cellule
/// sont adressables comme les autres).
#[derive(Clone, Debug)]
enum Seg {
    Key(String),
    Idx(usize),
}

/// Localise un bloc par identifiant, y compris imbriqué dans des
/// colonnes ou une cellule de tableau : chemin JSON complet.
fn find_block_path(doc: &Value, id: &str) -> Option<Vec<Seg>> {
    fn walk(value: &Value, id: &str, path: &mut Vec<Seg>) -> bool {
        match value {
            Value::Object(map) => {
                if map.get("id").and_then(Value::as_str) == Some(id) && map.contains_key("type") {
                    return true;
                }
                for (key, child) in map {
                    path.push(Seg::Key(key.clone()));
                    if walk(child, id, path) {
                        return true;
                    }
                    path.pop();
                }
                false
            }
            Value::Array(items) => {
                for (i, child) in items.iter().enumerate() {
                    path.push(Seg::Idx(i));
                    if walk(child, id, path) {
                        return true;
                    }
                    path.pop();
                }
                false
            }
            _ => false,
        }
    }
    let mut path = Vec::new();
    if walk(doc, id, &mut path) {
        Some(path)
    } else {
        None
    }
}

fn navigate_mut<'a>(doc: &'a mut Value, path: &[Seg]) -> Option<&'a mut Value> {
    let mut current = doc;
    for seg in path {
        current = match seg {
            Seg::Key(key) => current.get_mut(key)?,
            Seg::Idx(index) => current.get_mut(*index)?,
        };
    }
    Some(current)
}

/// Tableau parent du bloc visé par le chemin (insertion, suppression).
fn parent_array_mut<'a>(doc: &'a mut Value, path: &[Seg]) -> Option<&'a mut Vec<Value>> {
    navigate_mut(doc, &path[..path.len().saturating_sub(1)])?.as_array_mut()
}

fn block_mut<'a>(doc: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    let path = find_block_path(doc, id)?;
    navigate_mut(doc, &path)
}

fn str_field<'a>(op: &'a Value, key: &str) -> Result<&'a str, PatchError> {
    op.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| err(format!("champ « {key} » (chaîne) requis.")))
}

/// Applique les opérations à une copie du document.
/// Renvoie (nouveau document, changements rapportés).
pub fn apply_operations(
    doc: &Value,
    operations: &[Value],
) -> Result<(Value, Vec<Value>), PatchError> {
    let mut new_doc = doc.clone();
    let mut changes = Vec::new();
    for (index, op) in operations.iter().enumerate() {
        apply_one(&mut new_doc, op, &mut changes).map_err(|e| PatchError {
            operation_index: Some(index),
            ..e
        })?;
    }
    // Migration de schéma à l'écriture : l'ancien nom de code devient pagette.
    if new_doc.get("schema").and_then(Value::as_str) == Some(crate::model::LEGACY_SCHEMA_ID) {
        new_doc["schema"] = json!(crate::model::SCHEMA_ID);
    }
    let version = new_doc.get("version").and_then(Value::as_u64).unwrap_or(0);
    new_doc["version"] = json!(version + 1);
    Ok((new_doc, changes))
}

/// Fusion de champs de format sur un bloc (M4.6) : `null` retire le
/// champ (retour au défaut), les autres valeurs remplacent.
fn merge_block_format(
    doc: &mut Value,
    op: &Value,
    expected_type: &str,
    fields: &[&str],
    change_key: &str,
    changes: &mut Vec<Value>,
) -> Result<(), PatchError> {
    let kind = str_field(op, "op")?.to_string();
    let block_id = str_field(op, "block")?.to_string();
    let format = op
        .get("format")
        .and_then(Value::as_object)
        .ok_or_else(|| err("champ « format » (objet) requis."))?
        .clone();
    for key in format.keys() {
        if !fields.contains(&key.as_str()) {
            return Err(err(format!(
                "{kind} : champ inconnu « {key} » (attendus : {}).",
                fields.join(", ")
            )));
        }
    }
    let block = block_mut(doc, &block_id)
        .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
    if block.get("type").and_then(Value::as_str) != Some(expected_type) {
        return Err(err(format!(
            "le bloc « {block_id} » n'est pas un bloc {expected_type}."
        )));
    }
    let obj = block
        .as_object_mut()
        .ok_or_else(|| err("bloc illisible."))?;
    let mut changed = Vec::new();
    for (key, value) in format {
        let old = if value.is_null() {
            obj.remove(&key)
        } else {
            obj.insert(key.clone(), value.clone())
        };
        changed.push(json!({"field": key, "from": old, "to": value}));
    }
    changes.push(json!({"block": block_id, change_key: changed}));
    Ok(())
}

/// Run adressable d'un bloc paragraphe/titre/encadré (M4.7), en
/// matérialisant le run unique d'un titre/encadré en texte simple.
fn run_mut<'a>(
    doc: &'a mut Value,
    block_id: &str,
    run_index: usize,
) -> Result<&'a mut Value, PatchError> {
    let block =
        block_mut(doc, block_id).ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
    if !matches!(
        block.get("type").and_then(Value::as_str),
        Some("paragraph" | "heading" | "callout")
    ) {
        return Err(err(format!(
            "le bloc « {block_id} » n'a pas de runs adressables (paragraphe, titre, encadré)."
        )));
    }
    if block.get("runs").is_none() {
        let text = block
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        block["runs"] = json!([{"text": text}]);
        if let Some(obj) = block.as_object_mut() {
            obj.remove("text");
        }
    }
    let runs = block
        .get_mut("runs")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| err(format!("le bloc « {block_id} » n'a pas de runs.")))?;
    runs.get_mut(run_index)
        .ok_or_else(|| err(format!("run {run_index} hors limites dans « {block_id} ».")))
}

fn run_index_field(op: &Value) -> Result<usize, PatchError> {
    op.get("run")
        .and_then(Value::as_u64)
        .map(|i| i as usize)
        .ok_or_else(|| err("champ « run » (index entier) requis."))
}

fn apply_one(doc: &mut Value, op: &Value, changes: &mut Vec<Value>) -> Result<(), PatchError> {
    let kind = str_field(op, "op")?;
    match kind {
        "set_table_column_width" => {
            let block_id = str_field(op, "block")?.to_string();
            let column = op
                .get("column")
                .and_then(Value::as_u64)
                .ok_or_else(|| err("champ « column » (entier) requis."))?
                as usize;
            let width = str_field(op, "width")?.to_string();
            if !crate::model::is_valid_width(&width) {
                return Err(err(format!("largeur invalide « {width} ».")));
            }
            let block = block_mut(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            let columns = block
                .get_mut("columns")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| err(format!("le bloc « {block_id} » n'est pas un tableau.")))?;
            let col = columns
                .get_mut(column)
                .ok_or_else(|| err(format!("colonne {column} hors limites.")))?;
            let old = col.get("width").cloned().unwrap_or(Value::Null);
            col["width"] = json!(width);
            changes.push(json!({"block": block_id, "column": column, "from": old, "to": width}));
        }
        "insert_block" => {
            let new_block = op
                .get("block")
                .cloned()
                .ok_or_else(|| err("champ « block » requis."))?;
            let new_id = new_block
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| err("le bloc inséré doit avoir un id."))?
                .to_string();
            if find_block_path(doc, &new_id).is_some() {
                return Err(err(format!("identifiant déjà utilisé « {new_id} ».")));
            }
            if let Some(after) = op.get("after").and_then(Value::as_str) {
                let path = find_block_path(doc, after)
                    .ok_or_else(|| err(format!("bloc introuvable « {after} ».")))?;
                let at = match path.last() {
                    Some(Seg::Idx(index)) => index + 1,
                    _ => return Err(err("structure de blocs illisible.")),
                };
                parent_array_mut(doc, &path)
                    .ok_or_else(|| err("structure de blocs illisible."))?
                    .insert(at, new_block);
            } else if let Some(before) = op.get("before").and_then(Value::as_str) {
                let path = find_block_path(doc, before)
                    .ok_or_else(|| err(format!("bloc introuvable « {before} ».")))?;
                let at = match path.last() {
                    Some(Seg::Idx(index)) => *index,
                    _ => return Err(err("structure de blocs illisible.")),
                };
                parent_array_mut(doc, &path)
                    .ok_or_else(|| err("structure de blocs illisible."))?
                    .insert(at, new_block);
            } else {
                let section_id = op.get("section").and_then(Value::as_str);
                let sections = doc
                    .get_mut("sections")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| err("document sans sections."))?;
                let section = match section_id {
                    Some(id) => sections
                        .iter_mut()
                        .find(|s| s.get("id").and_then(Value::as_str) == Some(id))
                        .ok_or_else(|| err(format!("section introuvable « {id} ».")))?,
                    None => sections
                        .last_mut()
                        .ok_or_else(|| err("document sans sections."))?,
                };
                section
                    .get_mut("blocks")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| err("section sans blocs."))?
                    .push(new_block);
            }
            changes.push(json!({"inserted": new_id}));
        }
        "update_block" => {
            let block_id = str_field(op, "block")?.to_string();
            let fields = op
                .get("fields")
                .and_then(Value::as_object)
                .ok_or_else(|| err("champ « fields » (objet) requis."))?
                .clone();
            if fields.contains_key("id") || fields.contains_key("type") {
                return Err(err("update_block ne peut pas changer id ni type."));
            }
            let block = block_mut(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            let obj = block
                .as_object_mut()
                .ok_or_else(|| err("bloc illisible."))?;
            let mut changed = Vec::new();
            for (key, value) in fields {
                let old = obj.insert(key.clone(), value.clone());
                changed.push(json!({"field": key, "from": old, "to": value}));
            }
            changes.push(json!({"block": block_id, "updated": changed}));
        }
        "delete_block" => {
            let block_id = str_field(op, "block")?.to_string();
            let path = find_block_path(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            let at = match path.last() {
                Some(Seg::Idx(index)) => *index,
                _ => return Err(err("structure de blocs illisible.")),
            };
            parent_array_mut(doc, &path)
                .ok_or_else(|| err("structure de blocs illisible."))?
                .remove(at);
            changes.push(json!({"deleted": block_id}));
        }
        "move_block" => {
            let block_id = str_field(op, "block")?.to_string();
            let after = str_field(op, "after")?.to_string();
            if block_id == after {
                return Err(err("move_block : bloc et destination identiques."));
            }
            let path = find_block_path(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            let at = match path.last() {
                Some(Seg::Idx(index)) => *index,
                _ => return Err(err("structure de blocs illisible.")),
            };
            let block = parent_array_mut(doc, &path)
                .ok_or_else(|| err("structure de blocs illisible."))?
                .remove(at);
            // Re-localiser la destination après retrait.
            let path2 = find_block_path(doc, &after)
                .ok_or_else(|| err(format!("bloc introuvable « {after} ».")))?;
            let insert_at = match path2.last() {
                Some(Seg::Idx(index)) => index + 1,
                _ => return Err(err("structure de blocs illisible.")),
            };
            parent_array_mut(doc, &path2)
                .ok_or_else(|| err("structure de blocs illisible."))?
                .insert(insert_at, block);
            changes.push(json!({"moved": block_id, "after": after}));
        }
        "set_theme" => {
            let theme = op
                .get("theme")
                .cloned()
                .ok_or_else(|| err("champ « theme » requis."))?;
            let old = doc.get("theme").cloned().unwrap_or(Value::Null);
            doc["theme"] = theme.clone();
            changes.push(json!({"theme": {"from": old, "to": theme}}));
        }
        "set_page" => {
            let page = op
                .get("page")
                .and_then(Value::as_object)
                .ok_or_else(|| err("champ « page » (objet) requis."))?
                .clone();
            if doc.get("page").is_none() {
                doc["page"] = json!({});
            }
            let target = doc["page"]
                .as_object_mut()
                .ok_or_else(|| err("page illisible."))?;
            for (key, value) in page {
                target.insert(key, value);
            }
            changes.push(json!({"page_updated": true}));
        }
        "set_section_header" | "set_section_footer" => {
            let section_id = str_field(op, "section")?.to_string();
            let key = if kind == "set_section_header" {
                "header"
            } else {
                "footer"
            };
            let value = op.get(key).cloned().unwrap_or(Value::Null);
            let sections = doc
                .get_mut("sections")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| err("document sans sections."))?;
            let section = sections
                .iter_mut()
                .find(|s| s.get("id").and_then(Value::as_str) == Some(section_id.as_str()))
                .ok_or_else(|| err(format!("section introuvable « {section_id} ».")))?;
            if value.is_null() {
                section.as_object_mut().map(|o| o.remove(key));
            } else {
                section[key] = value;
            }
            changes.push(json!({"section": section_id, key: true}));
        }
        "add_table_row" => {
            let block_id = str_field(op, "block")?.to_string();
            let row = op
                .get("row")
                .cloned()
                .ok_or_else(|| err("champ « row » requis."))?;
            if !row.is_array() {
                return Err(err("« row » doit être une liste de cellules."));
            }
            let block = block_mut(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            if block.get("rows").is_none() {
                block["rows"] = json!([]);
            }
            block
                .get_mut("rows")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| err(format!("le bloc « {block_id} » n'est pas un tableau.")))?
                .push(row);
            changes.push(json!({"block": block_id, "row_added": true}));
        }
        "replace_text" => {
            let block_id = str_field(op, "block")?.to_string();
            let find = str_field(op, "find")?.to_string();
            let replacement = str_field(op, "replace")?.to_string();
            if find.is_empty() {
                return Err(err("replace_text : « find » vide."));
            }
            let block = block_mut(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            let count = replace_in_value(block, &find, &replacement);
            if count == 0 {
                return Err(err(format!(
                    "texte introuvable dans « {block_id} » : « {find} »."
                )));
            }
            changes.push(json!({"block": block_id, "replacements": count}));
        }
        "set_paragraph_format" => {
            // Typographie fine (M4.5) : fusion des champs de format du
            // paragraphe ; `null` retire le champ (retour au défaut).
            const FIELDS: [&str; 9] = [
                "align",
                "line_spacing",
                "space_before_pt",
                "space_after_pt",
                "indent_left_mm",
                "indent_right_mm",
                "first_line_indent_mm",
                "hanging_indent_mm",
                "tab_stops",
            ];
            let block_id = str_field(op, "block")?.to_string();
            let format = op
                .get("format")
                .and_then(Value::as_object)
                .ok_or_else(|| err("champ « format » (objet) requis."))?
                .clone();
            for key in format.keys() {
                if !FIELDS.contains(&key.as_str()) {
                    return Err(err(format!(
                        "set_paragraph_format : champ inconnu « {key} » (attendus : {}).",
                        FIELDS.join(", ")
                    )));
                }
            }
            let block = block_mut(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            if block.get("type").and_then(Value::as_str) != Some("paragraph") {
                return Err(err(format!(
                    "le bloc « {block_id} » n'est pas un paragraphe."
                )));
            }
            let obj = block
                .as_object_mut()
                .ok_or_else(|| err("bloc illisible."))?;
            let mut changed = Vec::new();
            for (key, value) in format {
                let old = if value.is_null() {
                    obj.remove(&key)
                } else {
                    obj.insert(key.clone(), value.clone())
                };
                changed.push(json!({"field": key, "from": old, "to": value}));
            }
            changes.push(json!({"block": block_id, "paragraph_format": changed}));
        }
        "set_run_format" => {
            // Formatage direct d'un run (M4.5), adressé par son index
            // dans les runs du bloc (paragraphe, titre, encadré).
            const FIELDS: [&str; 13] = [
                "bold",
                "italic",
                "code",
                "link",
                "sup",
                "sub",
                "underline",
                "strikethrough",
                "small_caps",
                "color",
                "highlight",
                "size_pt",
                "font",
            ];
            const BOOL_FIELDS: [&str; 8] = [
                "bold",
                "italic",
                "code",
                "sup",
                "sub",
                "underline",
                "strikethrough",
                "small_caps",
            ];
            let block_id = str_field(op, "block")?.to_string();
            let run_index = op
                .get("run")
                .and_then(Value::as_u64)
                .ok_or_else(|| err("champ « run » (index entier) requis."))?
                as usize;
            let format = op
                .get("format")
                .and_then(Value::as_object)
                .ok_or_else(|| err("champ « format » (objet) requis."))?
                .clone();
            for key in format.keys() {
                if !FIELDS.contains(&key.as_str()) {
                    return Err(err(format!("set_run_format : champ inconnu « {key} ».")));
                }
            }
            let block = block_mut(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            if !matches!(
                block.get("type").and_then(Value::as_str),
                Some("paragraph" | "heading" | "callout")
            ) {
                return Err(err(format!(
                    "set_run_format : le bloc « {block_id} » n'a pas de runs adressables (paragraphe, titre, encadré)."
                )));
            }
            // Titre/encadré en texte simple : matérialiser le run unique.
            if block.get("runs").is_none() {
                let text = block
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                block["runs"] = json!([{"text": text}]);
                if let Some(obj) = block.as_object_mut() {
                    obj.remove("text");
                }
            }
            let runs = block
                .get_mut("runs")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| err(format!("le bloc « {block_id} » n'a pas de runs.")))?;
            let run = runs
                .get_mut(run_index)
                .ok_or_else(|| err(format!("run {run_index} hors limites dans « {block_id} ».")))?;
            let obj = run.as_object_mut().ok_or_else(|| err("run illisible."))?;
            let mut changed = Vec::new();
            for (key, value) in format {
                let old = if value.is_null()
                    || (value == json!(false) && BOOL_FIELDS.contains(&key.as_str()))
                {
                    // false et null retirent le champ : forme canonique.
                    obj.remove(&key)
                } else {
                    obj.insert(key.clone(), value.clone())
                };
                changed.push(json!({"field": key, "from": old, "to": value}));
            }
            changes.push(json!({"block": block_id, "run": run_index, "run_format": changed}));
        }
        "set_list_format" => {
            // Numérotation et liste à cocher (M4.6).
            merge_block_format(
                doc,
                op,
                "list",
                &[
                    "ordered",
                    "numbering",
                    "levels",
                    "multilevel",
                    "start",
                    "continue",
                    "continue_from",
                    "checklist",
                ],
                "list_format",
                changes,
            )?;
        }
        "set_table_format" => {
            // Style et options de tableau (M4.6).
            merge_block_format(
                doc,
                op,
                "table",
                &[
                    "style",
                    "header_row",
                    "banded_rows",
                    "total_row",
                    "vertical_align",
                    "borders",
                    "repeat_header",
                    "row_breakable",
                ],
                "table_format",
                changes,
            )?;
        }
        "set_cell_format" => {
            // Présentation d'une cellule (M4.6) : row = -1 pour
            // l'en-tête, sinon index de ligne de données ; cell = index
            // de la cellule listée dans la ligne.
            const FIELDS: [&str; 4] = ["align", "vertical_align", "background", "borders"];
            let block_id = str_field(op, "block")?.to_string();
            let row = op
                .get("row")
                .and_then(Value::as_i64)
                .ok_or_else(|| err("champ « row » (entier, -1 = en-tête) requis."))?;
            let cell_index = op
                .get("cell")
                .and_then(Value::as_u64)
                .ok_or_else(|| err("champ « cell » (index entier) requis."))?
                as usize;
            let format = op
                .get("format")
                .and_then(Value::as_object)
                .ok_or_else(|| err("champ « format » (objet) requis."))?
                .clone();
            for key in format.keys() {
                if !FIELDS.contains(&key.as_str()) {
                    return Err(err(format!(
                        "set_cell_format : champ inconnu « {key} » (attendus : {}).",
                        FIELDS.join(", ")
                    )));
                }
            }
            let block = block_mut(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            if block.get("type").and_then(Value::as_str) != Some("table") {
                return Err(err(format!("le bloc « {block_id} » n'est pas un tableau.")));
            }
            let cells = if row < 0 {
                block.get_mut("header").and_then(Value::as_array_mut)
            } else {
                block
                    .get_mut("rows")
                    .and_then(Value::as_array_mut)
                    .and_then(|rows| rows.get_mut(row as usize))
                    .and_then(Value::as_array_mut)
            }
            .ok_or_else(|| err(format!("ligne {row} introuvable dans « {block_id} ».")))?;
            let cell = cells
                .get_mut(cell_index)
                .ok_or_else(|| err(format!("cellule {cell_index} hors limites (ligne {row}).")))?;
            // Cellule texte simple : matérialiser l'objet.
            if let Some(text) = cell.as_str().map(str::to_string) {
                *cell = json!({"text": text});
            }
            let obj = cell
                .as_object_mut()
                .ok_or_else(|| err("cellule illisible."))?;
            let mut changed = Vec::new();
            for (key, value) in format {
                let old = if value.is_null() {
                    obj.remove(&key)
                } else {
                    obj.insert(key.clone(), value.clone())
                };
                changed.push(json!({"field": key, "from": old, "to": value}));
            }
            changes.push(json!({
                "block": block_id, "row": row, "cell": cell_index,
                "cell_format": changed
            }));
        }
        "set_list_item_checked" => {
            // Cocher/décocher un item (M4.6), adressé par son chemin
            // d'indices dans les items imbriqués, ex. [1, 0].
            let block_id = str_field(op, "block")?.to_string();
            let item_path: Vec<usize> = op
                .get("item")
                .and_then(Value::as_array)
                .filter(|path| !path.is_empty())
                .and_then(|path| {
                    path.iter()
                        .map(|index| index.as_u64().map(|i| i as usize))
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or_else(|| err("champ « item » (chemin d'indices, ex. [1, 0]) requis."))?;
            let checked = op
                .get("checked")
                .and_then(Value::as_bool)
                .ok_or_else(|| err("champ « checked » (booléen) requis."))?;
            let block = block_mut(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            if block.get("type").and_then(Value::as_str) != Some("list") {
                return Err(err(format!("le bloc « {block_id} » n'est pas une liste.")));
            }
            let mut items = block
                .get_mut("items")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| err(format!("le bloc « {block_id} » n'a pas d'items.")))?;
            let mut item: Option<&mut Value> = None;
            for (depth, index) in item_path.iter().enumerate() {
                let current = items
                    .get_mut(*index)
                    .ok_or_else(|| err(format!("item {index} hors limites (niveau {depth}).")))?;
                if depth + 1 == item_path.len() {
                    item = Some(current);
                    break;
                }
                if let Some(text) = current.as_str().map(str::to_string) {
                    *current = json!({"text": text});
                }
                items = current
                    .get_mut("items")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| err("item sans sous-items sur le chemin demandé."))?;
            }
            let item = item.ok_or_else(|| err("item introuvable."))?;
            if let Some(text) = item.as_str().map(str::to_string) {
                *item = json!({"text": text});
            }
            let obj = item.as_object_mut().ok_or_else(|| err("item illisible."))?;
            let old = if checked {
                obj.insert("checked".into(), json!(true))
            } else {
                // Forme canonique : décoché = champ absent.
                obj.remove("checked")
            };
            changes.push(json!({
                "block": block_id, "item": item_path,
                "checked": {"from": old, "to": checked}
            }));
        }
        "set_caption" => {
            // Légende d'image/tableau (M4.7) : fusion, null retire.
            const FIELDS: [&str; 4] = [
                "caption",
                "caption_numbered",
                "caption_label",
                "caption_position",
            ];
            let block_id = str_field(op, "block")?.to_string();
            let format = op
                .get("format")
                .and_then(Value::as_object)
                .ok_or_else(|| err("champ « format » (objet) requis."))?
                .clone();
            for key in format.keys() {
                if !FIELDS.contains(&key.as_str()) {
                    return Err(err(format!(
                        "set_caption : champ inconnu « {key} » (attendus : {}).",
                        FIELDS.join(", ")
                    )));
                }
            }
            let block = block_mut(doc, &block_id)
                .ok_or_else(|| err(format!("bloc introuvable « {block_id} ».")))?;
            if !matches!(
                block.get("type").and_then(Value::as_str),
                Some("image" | "table")
            ) {
                return Err(err(format!(
                    "set_caption : le bloc « {block_id} » n'est ni une image ni un tableau."
                )));
            }
            let obj = block
                .as_object_mut()
                .ok_or_else(|| err("bloc illisible."))?;
            let mut changed = Vec::new();
            for (key, value) in format {
                let old = if value.is_null() {
                    obj.remove(&key)
                } else {
                    obj.insert(key.clone(), value.clone())
                };
                changed.push(json!({"field": key, "from": old, "to": value}));
            }
            changes.push(json!({"block": block_id, "caption_format": changed}));
        }
        "set_note" => {
            // Note de bas de page / de fin d'un run (M4.7) :
            // {op, block, run, kind: footnote|endnote, note: {text|runs}|null}.
            let block_id = str_field(op, "block")?.to_string();
            let run_index = run_index_field(op)?;
            let kind = str_field(op, "kind")?.to_string();
            if !matches!(kind.as_str(), "footnote" | "endnote") {
                return Err(err("set_note : kind attendu footnote ou endnote."));
            }
            let note = op.get("note").cloned().unwrap_or(Value::Null);
            let run = run_mut(doc, &block_id, run_index)?;
            let obj = run.as_object_mut().ok_or_else(|| err("run illisible."))?;
            let old = if note.is_null() {
                obj.remove(&kind)
            } else {
                obj.insert(kind.clone(), note.clone())
            };
            changes.push(json!({
                "block": block_id, "run": run_index,
                "note": {"kind": kind, "from": old, "to": note}
            }));
        }
        "set_cross_ref" => {
            // Renvoi croisé d'un run (M4.7) :
            // {op, block, run, cross_ref: {target, kind?}|null}.
            // Poser un renvoi vide le texte du run (généré au rendu) et
            // retire un éventuel lien (exclusifs).
            let block_id = str_field(op, "block")?.to_string();
            let run_index = run_index_field(op)?;
            let cross_ref = op.get("cross_ref").cloned().unwrap_or(Value::Null);
            let run = run_mut(doc, &block_id, run_index)?;
            let obj = run.as_object_mut().ok_or_else(|| err("run illisible."))?;
            let old = if cross_ref.is_null() {
                obj.remove("cross_ref")
            } else {
                obj.remove("link");
                obj.remove("field");
                obj.insert("text".into(), json!(""));
                obj.insert("cross_ref".into(), cross_ref.clone())
            };
            changes.push(json!({
                "block": block_id, "run": run_index,
                "cross_ref": {"from": old, "to": cross_ref}
            }));
        }
        "set_variables" => {
            // Déclarations de variables (M4.8) : remplacement complet,
            // ou null pour retirer toutes les déclarations.
            let variables = op.get("variables").cloned().unwrap_or(Value::Null);
            if !variables.is_null() && !variables.is_array() {
                return Err(err("set_variables : « variables » liste ou null attendu."));
            }
            let old = if variables.is_null() {
                doc.as_object_mut().and_then(|o| o.remove("variables"))
            } else {
                doc.as_object_mut()
                    .map(|o| o.insert("variables".into(), variables.clone()))
                    .unwrap_or(None)
            };
            changes.push(json!({"variables": {"from": old, "to": variables}}));
        }
        "set_values" => {
            // Valeurs de variables (M4.8) : fusion, null retire une valeur.
            let values = op
                .get("values")
                .and_then(Value::as_object)
                .ok_or_else(|| err("set_values : champ « values » (objet) requis."))?
                .clone();
            if doc.get("values").is_none() {
                doc["values"] = json!({});
            }
            let target = doc["values"]
                .as_object_mut()
                .ok_or_else(|| err("values illisible."))?;
            let mut changed = Vec::new();
            for (name, value) in values {
                let old = if value.is_null() {
                    target.remove(&name)
                } else {
                    target.insert(name.clone(), value.clone())
                };
                changed.push(json!({"variable": name, "from": old, "to": value}));
            }
            if target.is_empty() {
                doc.as_object_mut().map(|o| o.remove("values"));
            }
            changes.push(json!({"values": changed}));
        }
        "set_field" => {
            // Champ de run (M4.8) : {op, block, run, field|null}.
            // Poser un champ vide le texte et retire lien/renvoi.
            let block_id = str_field(op, "block")?.to_string();
            let run_index = run_index_field(op)?;
            let field = op.get("field").cloned().unwrap_or(Value::Null);
            let run = run_mut(doc, &block_id, run_index)?;
            let obj = run.as_object_mut().ok_or_else(|| err("run illisible."))?;
            let old = if field.is_null() {
                obj.remove("field")
            } else {
                obj.remove("link");
                obj.remove("cross_ref");
                obj.insert("text".into(), json!(""));
                obj.insert("field".into(), field.clone())
            };
            changes.push(json!({
                "block": block_id, "run": run_index,
                "field": {"from": old, "to": field}
            }));
        }
        other => return Err(err(format!("opération inconnue « {other} »."))),
    }
    Ok(())
}

/// Remplace dans les champs texte du bloc (text, runs[].text, items, cellules),
/// sans toucher aux identifiants ni aux types.
fn replace_in_value(value: &mut Value, find: &str, replacement: &str) -> usize {
    match value {
        Value::String(s) => {
            let count = s.matches(find).count();
            if count > 0 {
                *s = s.replace(find, replacement);
            }
            count
        }
        Value::Array(items) => items
            .iter_mut()
            .map(|i| replace_in_value(i, find, replacement))
            .sum(),
        Value::Object(map) => map
            .iter_mut()
            .filter(|(k, _)| {
                !matches!(
                    k.as_str(),
                    "id" | "type"
                        | "src"
                        | "width"
                        | "link"
                        | "style"
                        | "numbering"
                        | "levels"
                        | "background"
                        | "color"
                        | "highlight"
                        | "align"
                        | "vertical_align"
                        | "continue_from"
                        | "target"
                        | "kind"
                        | "caption_label"
                        | "caption_position"
                )
            })
            .map(|(_, v)| replace_in_value(v, find, replacement))
            .sum(),
        _ => 0,
    }
}
