---
name: pagette
description: Produire des documents PDF et DOCX propres avec pagette — écrire un document JSON structuré (schéma pagette/0.1), l'auditer géométriquement sur le rendu, corriger les diagnostics mesurés, exporter sous garde. CLI, MCP stdio et API HTTP donnent des diagnostics identiques. Utiliser pour rapports, lettres, cours, devis/factures en publipostage, mémoires, CV et affiches simples.
---

# pagette — produire un document propre, prouvé par la mesure

pagette est un moteur documentaire **headless** pour agents : tu écris un
document JSON structuré, pagette le rend, **mesure la page réelle**
(débordements en mm, titres orphelins, contrastes, polices…), te rend des
diagnostics actionnables localisés par identifiant de bloc, applique des
corrections sûres, et **bloque l'export PDF/DOCX tant qu'une erreur
subsiste**. Tu ne « devines » jamais la mise en page : tu la mesures.

Règle d'or : **ne jamais livrer un document sans audit à score 100**
(ou sans annoncer explicitement les diagnostics restants). `--force`
existe pour déroger ; il doit être un choix annoncé, jamais un réflexe.

## 1. Installation et vérification

Binaire unique, aucune dépendance système, polices embarquées.

```bash
# Depuis l'archive de distribution : décompresser, puis
./pagette doctor        # version, schéma, polices, limites, non-implémenté
./pagette schema --summary
./pagette diagnostics   # catalogue des 18 codes, en JSON

# Depuis les sources (Rust stable requis) :
cargo build --release   # binaire : target/release/pagette
```

`pagette doctor` est la source de vérité sur ce que le binaire sait faire
et ne sait pas encore faire (`not_yet_implemented`). Lis-le avant de
promettre quoi que ce soit.

## 2. La boucle : créer → auditer → corriger → exporter

```bash
pagette init rapport.json --theme rapport --title "Rapport trimestriel"
# … tu écris/complètes le JSON (voir §4) …
pagette validate rapport.json     # schéma + règles, erreurs par chemin JSON
pagette audit rapport.json        # rendu + diagnostics + score (0-100)
pagette fix rapport.json --safe --out rapport-corrige.json   # corrections sûres + re-audit
pagette audit rapport-corrige.json                           # doit dire score 100
pagette export rapport-corrige.json --to pdf,docx --out dist # gardé : refus si erreur
pagette preview rapport-corrige.json --pages 1-3 --out dist  # PNG par page, pour regarder
pagette inspect rapport-corrige.json                         # structure, blocs, géométrie
```

Sortie JSON sur stdout (`--format text` pour un résumé humain).
Codes de sortie stables, à tester dans tes scripts :

| Code | Sens |
|---|---|
| 0 | ok, aucun diagnostic bloquant |
| 2 | diagnostics bloquants (erreurs) — corriger, pas forcer |
| 3 | entrée invalide (JSON, schéma, chemin, budget) |
| 4 | erreur moteur — signaler, ne pas boucler |

Score : `100 − 25×erreurs − 5×avertissements`, plancher 0. L'export est
bloqué par les **erreurs** ; vise quand même zéro diagnostic : un
avertissement est un défaut réel mesuré (page presque vide, contraste…).

Chaque diagnostic a la forme stable :

```json
{"code":"TABLE_OVERFLOW_X","severity":"error","block":"ventes","page":2,
 "bbox_mm":{"x":18.0,"y":40.0,"width":200.2,"height":34.1},
 "measure":{"overflow_mm":26.1,"table_width_mm":200.2,"text_width_mm":174.0},
 "cause":"…","message":"Le tableau « ventes » dépasse sa zone utile de 26,1 mm…",
 "fixes":[{"id":"scale_columns","kind":"auto","safe":true,"patch":[…]}]}
```

`block` est l'identifiant stable que **tu** as donné au bloc : corrige par
patch adressé à cet identifiant, jamais par numéro de ligne.

### Corriger

1. `pagette fix doc.json --safe` applique les corrections marquées ★ au
   catalogue (§6), puis **re-audite** et rapporte les changements. C'est
   la première chose à essayer.
2. Pour le reste, applique le `patch` suggéré dans `fixes[]` ou écris le
   tien (§5) : `pagette apply doc.json patch.json --dry-run` d'abord.
   Les patches sont transactionnels ; en mode strict, un patch qui dégrade
   le score est rejeté (`--permissive` pour passer outre, en l'annonçant).
3. Re-audite après chaque correction. La boucle se termine à score 100,
   pas quand « ça a l'air bien ».

## 3. Recette : un rapport de 5 pages, sommaire, tableau, image

C'est le critère d'acceptation de pagette ; voici la marche exacte.

1. `pagette init rapport.json --theme rapport --title "…"` puis remplace
   les blocs par : titre H1, `toc` (depth 2), puis 4–5 sections H2
   séparées par `page_break`, chacune avec 2–3 paragraphes justifiés
   (`align:"justify"`, ~120 mots chacun), un `table` banded à légende
   numérotée, une `image` avec `alt` et légende numérotée, un `callout`.
2. Largeurs de tableau : la zone utile A4 avec marges 18 mm vaut
   **174 mm**. Donne au plus 174 mm de colonnes fixes, ou utilise `1fr`
   pour la colonne élastique. Un tableau de 200 mm produit
   `TABLE_OVERFLOW_X` mesuré — c'est fait pour être vu.
3. Image : chemin **relatif** sous l'espace de travail (`assets/…`),
   `alt` obligatoire, `width_mm` ≤ zone utile, résolution effective
   ≥ 150 dpi sinon `IMAGE_LOW_RESOLUTION`.
4. `pagette audit` → corrige jusqu'à score 100 → `pagette export
   --to pdf,docx`. Vérifie le PDF (`preview` PNG) et que le DOCX
   s'ouvre ; annonce pages, score et fichiers produits.

Le corpus doré (`corpus/rapport.json`, 5 pages, score 100) est un modèle
copiable de cette recette, comme `corpus/lettre.json`, `cours.json`,
`memoire.json` (notes, renvois), `cv.json`, `affiche.json` et
`devis-facture.json` (publipostage).

## 4. Le schéma `pagette/0.1` en bref

`pagette schema` donne le schéma JSON complet (source unique des trois
interfaces) ; `pagette schema --summary` l'essentiel. Structure :

```json
{"schema":"pagette/0.1","id":"mon-doc",
 "metadata":{"title":"Titre","author":"…","lang":"fr","subject":"…","keywords":[]},
 "page":{"size":"A4|A5|Letter","landscape":false,
         "margins_mm":{"top":20,"right":18,"bottom":20,"left":18}},
 "theme":"rapport|lettre|cours",
 "sections":[{"id":"corps",
   "header":{"text":"…","align":"right"},
   "footer":{"text":"{page}/{pages}","align":"center"},
   "blocks":[ … ]}]}
```

- **Thème** : nom (`rapport`, `lettre`, `cours`) ou jetons personnalisés
  `{"name":"rapport","accent":"#1a4d99","text":"#…","muted":"#…",
  "surface":"#…","font":"Libertinus Serif","body_pt":11,"h1_pt":22,…}`.
  Les contrastes des jetons sont audités (WCAG AA).
- **Polices embarquées seulement** : Libertinus Serif, New Computer
  Modern (+ Math), DejaVu Sans Mono. Toute autre famille →
  `FONT_MISSING` ; caractère non couvert → `GLYPH_MISSING`. Ne promets
  jamais une police système.
- **Blocs** (chacun avec `id` stable unique) : `heading` (level 1–4),
  `paragraph` (runs), `list`, `table`, `image`, `callout`
  (note/warning/quote), `columns` (2–3, blocs imbriqués), `toc`,
  `caption_list` (figures/tables), `endnotes`, `page_break`,
  `column_break`. Sections : en-tête/pied (`{page}`/`{pages}`), colonnes.
- **Runs** de paragraphe : `{"text":"…","bold":true,"italic":true,
  "underline":true,"strikethrough":true,"small_caps":true,"code":true,
  "sup":true,"sub":true,"link":"https://…|#id-de-bloc","color":"#rrggbb",
  "highlight":"#rrggbb","size_pt":12,"font":"DejaVu Sans Mono"}` plus
  `footnote`/`endnote` (`{"text":"…"}` ou `{"runs":[…]}`), `cross_ref`
  (`{"kind":"label|text|page|label_page","target":"id"}`) et `field` (§7)
  avec `text:""`. `\t` dans un run saute au taquet `tab_stops` suivant
  (paragraphes : `align`, `line_spacing`, `space_before_pt/after_pt`,
  retraits `first_line_indent_mm`/`hanging_indent_mm`/`indent_left_mm`,
  `tab_stops:[{"position_mm":150,"align":"right","leader":"dot"}]`).
- **Listes** : `items` (chaînes ou `{"text":…,"items":[…],"checked":…}`),
  `ordered`, `numbering`/`levels` (decimal, lower_alpha, roman…),
  `start`, `continue`/`continue_from`, `checklist:true`, `multilevel`.
- **Tableaux** : `columns:[{"width":"60mm|1fr|auto","align":"right",
  "background":"#…","vertical_align":"center"}]`, `header`, `rows`
  (cellules chaînes ou `{"text":…,"colspan":2,"rowspan":2,"blocks":[…],
  "background":"#…","borders":{…}}`), `style`
  (grid/banded/minimal/plain), `repeat_header`, `row_breakable`,
  `header_row`, `banded_rows`, `total_row`, `caption` +
  `caption_numbered`/`caption_label`/`caption_position`.
- **Images** : `src` relatif confiné à l'espace de travail (jamais d'URL,
  jamais `..`, jamais de base64), `alt` obligatoire, `width_mm`,
  `height_mm`, légende comme les tableaux.
- **Budgets** : 5 000 blocs, 8 Mio de JSON, image 32 Mio. Au-delà :
  erreur structurée, pas de plantage.

En cas de doute sur un champ : `pagette schema` et lis la description du
champ ; `pagette validate` localise l'erreur par chemin JSON
(`$.sections[0].blocks[2].id`).

## 5. Patches (23 opérations)

Un patch est un tableau JSON d'opérations transactionnelles :

```json
[{"op":"set_table_column_width","block":"ventes","column":0,"width":"69.6mm"},
 {"op":"replace_text","block":"intro","find":"ancien","replace":"nouveau"},
 {"op":"insert_block","section":"corps","after":"intro",
  "block":{"id":"note","type":"callout","kind":"note","text":"…"}}]
```

Opérations : `insert_block`, `update_block`, `delete_block`,
`move_block`, `set_theme`, `set_page`, `set_section_header`,
`set_section_footer`, `set_table_column_width`, `add_table_row`,
`replace_text`, `set_paragraph_format`, `set_run_format`,
`set_list_format`, `set_table_format`, `set_cell_format`,
`set_list_item_checked`, `set_caption`, `set_note`, `set_cross_ref`,
`set_variables`, `set_values`, `set_field`. Détail des champs :
`pagette schema` (`$defs/operation`). Toujours `--dry-run` d'abord ;
le résultat rapporte score avant/après.

## 6. Diagnostics (18 codes) et corrections

`pagette diagnostics` donne le catalogue complet en JSON (sévérité,
famille, mesure, correction, ★ = correction sûre automatique).
`docs/DIAGNOSTICS.md` le détaille avec exemples mesurés.

| Code | Sév. | ★ | Réflexe |
|---|---|---|---|
| TABLE_OVERFLOW_X | error | ★ | fix --safe réduit les colonnes fixes proportionnellement |
| TEXT_OVERFLOW | error | ★ | fix --safe autorise la coupure des mots longs |
| BLOCK_CLIPPED | error | | réduire/déplacer le bloc coupé par un bord |
| HEADING_ORPHAN | error | ★ | keep_with_next ou saut avant le titre |
| WIDOW_ORPHAN_LINES | warning | ★ | contrôle veuves/orphelines, sinon keep_together |
| TABLE_HEADER_NOT_REPEATED | warning | ★ | repeat_header |
| TABLE_ROW_SPLIT | warning | ★ | row_breakable=false |
| COLUMN_IMBALANCE | warning | ★ | saut de colonne au point d'équilibre mesuré |
| PAGE_NEARLY_EMPTY | warning | | retirer le saut de page en trop |
| IMAGE_TOO_LARGE | error | ★ | réduire à la largeur utile |
| IMAGE_LOW_RESOLUTION | warning | | asset plus grand ou affichage plus petit (≥150 dpi) |
| CONTRAST_TOO_LOW | warning | | ajuster jeton/couleur/fond au seuil WCAG AA |
| FONT_MISSING | error | | choisir une police embarquée (§4) |
| GLYPH_MISSING | error | | remplacer le caractère non couvert |
| TOC_STALE | warning | ★ | régénérer les entrées depuis le rendu |
| LINK_BROKEN | warning | | corriger la cible du lien/renvoi |
| VARIABLE_UNRESOLVED | error | | fournir/déclarer la variable (§7) |
| BLOCK_NOT_MEASURED | warning | | garde moteur : vérifier le bloc, signaler si visible |

## 7. Variables, champs et publipostage

Un modèle déclare des `variables` typées et les insère par `{{nom}}`
dans les textes, ou par des runs `field` :

```json
"variables":[
  {"name":"client","type":"text","required":true},
  {"name":"quantite","type":"integer","required":true,"min":1},
  {"name":"prix","type":"currency","currency":"XOF","locale":"fr-BJ","required":true},
  {"name":"total","type":"currency","currency":"XOF","locale":"fr-BJ",
   "expression":"quantite * prix"}],
"values":{"client":"Exemple","quantite":2,"prix":15000}
```

Types : text, number, integer, boolean, date, time, datetime, currency ;
`default`, `format`, `locale` (fr-FR, fr-BJ, en-US, en-GB, de-DE, es-ES),
contraintes (min/max, choices, longueurs), `expression` calculée
(arithmétique sur variables numériques, `round(…)`). Champs `field` :
page, pages, date, time, datetime, title, author, subject, keywords,
variable, merge_field, if (condition sur variable). Un bloc peut porter
une `condition` d'affichage. Variable requise manquante ou mal typée =
`VARIABLE_UNRESOLVED` localisé, export bloqué — jamais de `{{…}}` livré
tel quel en silence.

```bash
pagette merge modele.json enregistrements.json --out dist/fusion
pagette merge modele.json enregistrements.csv --mode combined --out dist/fusion
# --to pdf,docx,json ; --delimiter ; --now 2026-12-20T14:30:00 (reproductibilité)
```

Modes : `separate` (un document par enregistrement) et `combined`
(multi-sections). **Garde par enregistrement** : un enregistrement
défectueux est bloqué/exclu et rapporté, les autres passent ; lis le
rapport (`records_ok`, diagnostics par enregistrement) et annonce-le.
Limites : 200 enregistrements, CSV 2 Mio, fichier 4 Mio, 200 champs,
valeurs de 10 000 caractères, 200 variables. CSV : délimiteur détecté,
nombres français (`15 000 FCFA`, `0,1`), oui/non, dates jj/mm/aaaa.

## 8. MCP (agents) — l'interface recommandée

```bash
pagette mcp --root /chemin/espace-de-travail   # stdio, SDK officiel rmcp
```

Configuration client (Claude Code, Cursor, clients MCP stdio) :

```json
{"mcpServers":{"pagette":{"command":"/chemin/vers/pagette",
  "args":["mcp","--root","/chemin/vers/espace-de-travail"]}}}
```

Outils : `document_create`, `document_validate`, `document_audit`,
`document_fix`, `document_apply_patch`, `document_export`,
`document_merge`, `document_preview`, `document_inspect`,
`pagette_schema`, `pagette_diagnostics`, `pagette_doctor`.
Ressources : `pagette://schema`, `pagette://diagnostics`,
`pagette://themes`, `pagette://examples/…` (rapport défectueux, exemple
complet, typographie, références, publipostage, listes-tableaux).
Chaque outil accepte `document` inline ou `path` relatif à la racine,
confiné (absolu, `..` et liens sortants refusés) ; les assets sont des
chemins relatifs sous la racine. Payloads identiques au CLI en
`structuredContent` ; `isError` vrai dès qu'un diagnostic bloquant
subsiste — lis quand même le payload complet avant de corriger.
MCP Streamable HTTP n'existe pas en v0.1 : stdio seulement.

## 9. API HTTP (auto-hébergée)

```bash
PAGETTE_API_TOKEN='un-jeton-long-et-secret' pagette serve --root /chemin/espace
# écoute 127.0.0.1:8787 par défaut ; jeton obligatoire hors localhost
curl -s localhost:8787/v1/health
curl -s -H "Authorization: Bearer $PAGETTE_API_TOKEN" \
     -H "Content-Type: application/json" \
     -d '{"document":{…}}' localhost:8787/v1/audit
curl -s -H "Authorization: Bearer $PAGETTE_API_TOKEN" \
     -H "Content-Type: application/json" \
     -d '{"document":{…},"to":["pdf","docx"]}' localhost:8787/v1/export
# export : fichiers en base64 dans la réponse, aucun écrit serveur
```

Routes : `POST /v1/validate|audit|fix|apply|export|merge|preview|inspect`,
`GET /v1/health|schema|diagnostics|doctor`. Statuts : 200 ok,
422 diagnostics bloquants (diagnostics joints), 400 entrée invalide,
401 sans/mauvais jeton, 413 corps trop gros, 429 concurrence pleine,
504 timeout. Limites : `--max-body-bytes`, `--timeout-secs`,
`--max-concurrency`, `--host`, `--port`, `--root`. TLS non inclus :
reverse proxy attendu. Ne mets jamais le jeton dans un document,
un dépôt ou un journal ; variable d'environnement seulement.

Les trois interfaces partagent le même noyau : même document + même
racine = mêmes diagnostics, au champ près (`duration_ms` excepté).
Si CLI et MCP/API divergent, c'est un bug : rapporte-le avec le document.

## 10. Limites honnêtes (à annoncer, pas à cacher)

- **Word réel non vérifié** : le DOCX est vérifié sous LibreOffice
  (ouverture, conversion, pagination proche) ; l'ouverture dans
  Microsoft Word, la régénération du champ TOC et les colonnes Word
  restent à confirmer sur Office. Dis-le quand tu livres un DOCX.
- La pagination DOCX est recalculée par Word/LibreOffice avec ses
  polices : l'audit géométrique est celui du rendu PDF (Typst), pas
  celui du DOCX. Les numéros pré-remplis du sommaire DOCX sont les
  pages du rendu jusqu'à régénération du champ.
- Polices : familles embarquées seulement (§4) ; pas de police
  utilisateur, pas de police système.
- Couverture mesurée : **64,5 % pondéré** des usages documentaires
  réels (91 fonctionnalités Word/LibreOffice, méthode et sensibilité
  dans le README). Formulaires, révision/suivi de modifications,
  bibliographie automatique et import DOCX fidèle ne sont pas couverts
  en v0.1 : ne les promets pas.
- Détails fins : interligne multiple seulement ; souligné/barré simples ;
  tabulations pensées pour les lignes courtes ; cases à cocher en
  symbole, pas en contrôle Word ; notes sans redémarrage de
  numérotation ; dates/heures en UTC sans base de fuseaux.
- API : le timeout répond 504 mais le travail CPU lancé finit en
  arrière-plan ; concurrence pleine = 429 sans file d'attente.

## 11. Dépannage express

| Symptôme | Cause probable | Geste |
|---|---|---|
| exit 3, erreurs par chemin | schéma/règles | corriger aux chemins indiqués, re-validate |
| export refusé exit 2 | erreur de diagnostic | audit → fix --safe → re-audit ; pas --force |
| TABLE_OVERFLOW_X | colonnes fixes > zone utile (174 mm A4) | fix --safe ou `1fr` |
| FONT_MISSING / GLYPH_MISSING | police/caractère non embarqué | famille embarquée, caractère couvert |
| VARIABLE_UNRESOLVED | valeur manquante/mal typée | values, enregistrement, défaut ou type |
| image introuvable | chemin hors racine ou `..` | asset relatif sous l'espace de travail |
| PAGE_NEARLY_EMPTY | page_break en trop | retirer le saut, re-auditer |
| MCP isError mais payload complet | diagnostic bloquant | corriger selon le payload, re-auditer |

## 12. Ce qu'un bon livrable annonce

Fichiers produits (chemins), pages, score d'audit final et diagnostics
restants (zéro, ou la liste assumée), interface utilisée, et les limites
qui comptent pour le destinataire (Word non vérifié pour un DOCX,
polices embarquées, données fictives si c'est un exemple). Un document
sans son score d'audit est un document non terminé.
