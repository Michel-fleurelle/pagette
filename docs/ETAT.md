# État de pagette — M0-M5 (préparation locale, rien de publié)

Ce fichier dit ce qui est fait, ce qui est différé et ce qui est mesuré.
Rien n'est simulé : ce qui n'est pas implémenté est listé en « Différé »
et dit par `pagette doctor` (`not_yet_implemented`).

## Fait (M0 socle)

- Workspace Cargo 7 crates à M0, 8 depuis M4 (core, backend-typst,
  export-docx, service, cli, mcp, api,
  bin), licence Apache-2.0, `.gitignore`, README de développement.
- CI locale reproductible : `scripts/ci.sh` (fmt --check, clippy
  `-D warnings`, tests). Workflow GitHub Actions préparé dans
  `.github/workflows/ci.yml`, inactif tant qu'il n'y a pas de dépôt.
- Binaire unique `pagette` : `doctor` et `schema` (schéma JSON `pagette/0.1`
  publié depuis `schema/pagette-0.1.schema.json`, source unique embarquée).
- Typst épinglé exactement `=0.15.1`, isolé dans `backend-typst`.

## Fait (M1 noyau et parité CLI)

- Modèle v0.1 : metadata, page (A4/A5/Letter, paysage, marges), thèmes à
  jetons (rapport, lettre, cours + jetons personnalisés), sections avec
  en-tête/pied (`{page}`/`{pages}`) et colonnes, sommaire automatique,
  heading 1-4, paragraph runs (gras, italique, lien externe/interne, code,
  exposant, indice), listes imbriquées (3 niveaux), tableaux (en-tête
  répété ou non, largeurs mm/cm/pt/fr/auto, alignements, colspan/rowspan),
  images avec alt obligatoire et légende, encadrés note/warning/quote,
  colonnes 2-3 imbriquées, sauts de page/colonne.
- Validation : erreurs localisées par chemin JSON, identifiants stables
  uniques vérifiés, budgets (5 000 blocs, 8 Mio JSON, image 32 Mio).
- Backend Typst : génération avec plages Span par bloc (imbriqués inclus,
  attribution au plus petit intervalle), World confiné (polices embarquées
  uniquement, aucun réseau, assets canonicalisés dans l'espace de travail,
  liens symboliques sortants refusés), géométrie page/bbox/fragments,
  PDF via typst-pdf, aperçus PNG via typst-render.
- Diagnostics M1 mesurés et testés : `TABLE_OVERFLOW_X`, `IMAGE_TOO_LARGE`,
  `HEADING_ORPHAN`, `LINK_BROKEN`, `BLOCK_NOT_MEASURED`.
  Score 100 − 25/erreur − 5/avertissement.
- Corrections sûres `fix --safe` avec re-audit obligatoire et rapport des
  changements ; patches transactionnels (11 opérations spec §7), `dry-run`,
  rejet en mode strict si le score se dégrade, `--permissive` avec
  avertissement explicite.
- CLI au contrat spec : init, validate, audit, fix, apply, export
  (gardé, `--force` explicite), preview, inspect, schema, doctor ;
  JSON stable, codes 0/2/3/4, `--format text` en résumé humain.
- Export DOCX en OOXML direct : styles Heading 1-4, listes numérotées
  réelles, tableau réel (largeurs, en-tête ombré répété), en-têtes/pieds
  avec champs PAGE/NUMPAGES, images embarquées avec alt, liens.
- Parité prototype démontrée par `scripts/demo.sh` avec assertions et par
  les tests d'intégration du binaire.

## Fait (M2 catalogue de diagnostics)

- Catalogue spec §8 complet : 16 codes + `BLOCK_NOT_MEASURED` (garde
  moteur), sévérités et corrections sûres ★ conformes à la spec, format
  diagnostic stable (`code`, `severity`, `block`, `page`, `bbox_mm`,
  `measure`, `cause`, `message`, `fixes[]`). Listable en JSON par
  `pagette diagnostics`, documenté dans `docs/DIAGNOSTICS.md` (généré par
  `scripts/gen-diagnostics-doc.py` depuis le catalogue et les fixtures).
- Mesures réelles, source dite dans chaque diagnostic : géométrie du rendu
  (lignes de texte, lignes de tableau par plage Span typée, contenu par
  page, clips, fragments par colonne) pour les débordements, la pagination
  et le déséquilibre ; asset + rendu pour `IMAGE_LOW_RESOLUTION` (seuil
  150 dpi, PNG/JPEG/GIF/WebP lus sans dépendance, SVG ignoré) ; modèle
  (thème, WCAG AA 4,5:1) pour `CONTRAST_TOO_LOW` ; polices embarquées
  (famille + couverture Unicode) pour `FONT_MISSING`/`GLYPH_MISSING` ;
  modèle + rendu pour `TOC_STALE` (instantané `entries` du sommaire).
- Nouveaux champs modèle, validés et au schéma : `keep_with_next` et
  `allow_breaks` (titre), `widow_orphan_control`, `keep_together`,
  `allow_breaks` (paragraphe), `allow_breaks` (liste, encadré),
  `row_breakable` (tableau), `entries` (sommaire). Générés en Typst
  (sticky, coûts veuve/orpheline, breakable, ZWSP) et mappés en DOCX
  (keepNext, widowControl, keepLines, cantSplit).
- `fix --safe` en boucle fix → ré-audit (max 8 itérations, opérations
  dédupliquées) : une itération qui dégrade le score ou crée une erreur
  est rejetée et rapportée (`rejected_iteration`), jamais appliquée en
  silence. Rapport : `before`/`after`/`changes`/`iterations`.
- Fixtures `tests/fixtures/diagnostics/` : pour chacun des 16 codes, un
  document défectueux dédié (exactement le diagnostic attendu) et une
  variante corrigée (score 100, zéro diagnostic) ; les 9 corrections ★
  atteignent 100 par `fix --safe`. Corpus combiné corrigeable
  (5 diagnostics, score 15 → 100) et corpus non corrigeable (erreurs
  restantes rapportées, exit 2, export bloqué). Démo reproductible avec
  assertions : `scripts/demo-m2.sh`.
- Faux positifs traqués : exemple complet et rapport corrigé à 100 ;
  tolérance texte 1,2 mm (justification) ; saut explicite après un titre
  respecté ; dernière page courte non punie ; crop d'image voulu
  (largeur + hauteur) non signalé ; pas de double comptage
  TEXT_OVERFLOW/BLOCK_CLIPPED ni IMAGE_TOO_LARGE/BLOCK_CLIPPED.
- Découverte M2 : un lien interne cassé faisait échouer la compilation
  Typst ; le backend le rend en texte simple et l'audit émet
  `LINK_BROKEN`. L'exemple complet a reçu un saut de colonne explicite et
  une bannière haute résolution (1600×800) : sans cela, Typst n'équilibre
  pas un contenu court en colonnes et l'image était à 38 dpi.


## Fait (M3 DOCX au niveau)

- Sommaire natif Word : champ `TOC \o "1-N" \h \z \u` (N = profondeur du
  modèle), titre en style TOC Heading (hors sommaire, outlineLvl 9),
  entrées pré-remplies en styles TOC 1-4 (points de conduite, tabulation
  droite), chacune lien interne vers le signet `_TocNNNNNN` du titre avec
  champ `PAGEREF` dont le résultat est la page mesurée sur le rendu Typst.
  `word/settings.xml` porte `w:updateFields` : Word propose de régénérer
  les champs à l'ouverture. Signets posés sur tous les titres et sur tout
  bloc visé par un renvoi interne ; renvois internes en `w:hyperlink
  w:anchor`, externes en relations, style Hyperlink (accent du thème).
- Colonnes Word réelles : le corps est découpé en tronçons de section
  séparés par des sauts continus (`w:type continuous`) ; un bloc `columns`
  et les colonnes de page d'une section deviennent `w:cols` avec gouttière
  du modèle, retour explicite à 1 colonne ensuite, en-tête/pied portés par
  chaque tronçon, saut de colonne explicite en `w:br type="column"`
  (hors colonnes : saut de page). Largeur disponible recalculée par
  tronçon pour les tableaux et images.
- Fidélité modèle → DOCX : police/couleurs/tailles du thème dans les
  styles (docDefaults, Normal, Heading 1-4, TOC, Caption, Hyperlink,
  langue du document), code en DejaVu Sans Mono ombré, encadrés en tableau
  une cellule (fond, bordure gauche 2,5 pt, marges internes 10 pt, quote
  en italique), tableaux à largeurs résolues (`fr`/`auto` se partagent la
  largeur restante, aucune colonne à 0), `tblW`/`gridCol`/`tcW` cohérents,
  en-tête répété `tblHeader` + `cantSplit`, alignements, `gridSpan` et
  `vMerge` avec cellules de continuation émises (le modèle ne les liste
  pas), marges de cellule proches de l'inset Typst, listes avec une
  instance de numérotation par bloc (chaque liste ordonnée redémarre à 1,
  puces •/–/▪ par niveau), images avec `descr` (alt) et `title`
  (légende), en-têtes/pieds PAGE/NUMPAGES avec résultat pré-rempli,
  keepNext/keepLines/widowControl vérifiés. Ordre des éléments OOXML
  conforme au schéma (pPr, rPr, tblPr, trPr, tcPr, sectPr).
- Ouverture réelle vérifiée sous LibreOffice 24.2.7 headless
  (`scripts/demo-m3.sh`) : exemples et 16 fixtures corrigées exportés en
  DOCX puis convertis en PDF sans erreur (18/18). Pagination LibreOffice
  vs Typst : rapport 3 = 3 pages ; fixtures 15/16 identiques, écart max
  1 page ; exemple complet 3 pages LO contre 2 Typst (voir limites).
  Inspection visuelle des pages rendues (sommaire à points de conduite,
  colonnes côte à côte, tableau fusionné, encadré) et réouverture
  python-docx (styles Heading/TOC/List/Caption reconnus, XML bien formé
  dans toutes les parties). Critère d'acceptation spec n°4 démontré pour
  LibreOffice ; Word réel reste à vérifier sur une machine Windows/Office
  (procédure : ouvrir `dist/m3/exemple-complet.docx`, accepter la mise à
  jour des champs, contrôler sommaire, colonnes et tableau).
- Tests : 5 tests structurels DOCX ajoutés (`crates/export-docx/tests/`),
  25 tests Cargo au total, CI verte, démos M1/M2/M3 rejouées sur le
  binaire final.

## Fait (M4 MCP et API)

- **Refactorisation préalable** : la logique d'opérations (audit, fix,
  patch, export, aperçu, inspect, schéma, catalogue, doctor, création)
  a quitté l'adaptateur CLI pour un nouveau crate `pagette-service`.
  CLI, MCP et API sont trois adaptateurs minces sur les mêmes
  fonctions ; même document + même racine = même payload JSON
  (`duration_ms` excepté). Statuts traduits : CLI 0/2/3/4, HTTP
  200/422/400/500, MCP `isError` si statut non nul.
- **MCP stdio** (`pagette mcp [--root <dossier>]`, SDK officiel `rmcp`
  épinglé `=3.16.0`, features minimales `server` + `transport-io`, sans
  macros ni chrono) : 11 outils — `document_create`, `document_validate`,
  `document_audit`, `document_fix`, `document_apply_patch`,
  `document_export`, `document_preview`, `document_inspect`,
  `pagette_schema`, `pagette_diagnostics`, `pagette_doctor` — et
  5 ressources (`pagette://schema`, `diagnostics`, `themes`, exemples
  défectueux et complet). Le schéma d'entrée de l'argument `document`
  est le schéma publié `pagette/0.1` embarqué tel quel (source unique).
  Chaque outil accepte `document` inline ou `path` relatif à l'espace
  de travail, confiné (`resolve_in_root` : absolu, `..` sortant et
  liens symboliques sortants refusés) ; exports/aperçus écrits sous la
  racine ; fix/apply renvoient le document et écrivent si `path`/`out`.
  Travail CPU en `spawn_blocking`, arrêt propre sur EOF.
- **API HTTP** (`pagette serve`, `axum` épinglé `=0.8.9`, `tokio`
  `=1.54.2`) : `POST /v1/validate|audit|fix|apply|export|preview|inspect`,
  `GET /v1/health|schema|diagnostics|doctor`. Enveloppe
  `{"document": {…}, …options}` ou document nu. Écoute `127.0.0.1:8787`
  par défaut ; jeton `PAGETTE_API_TOKEN` (Bearer ou `X-Pagette-Token`,
  comparaison à temps constant) exigé sur tout sauf `/v1/health` dès
  qu'il est défini, et obligatoire hors localhost (refus de démarrage
  sinon, exit 3) ; sans jeton en localhost, avertissement au démarrage.
  Corps borné 12 Mio par défaut (413), timeout 30 s (504), concurrence
  4 par défaut sans file (429), journaux méthode/chemin/statut/durée
  sans contenu, arrêt gracieux Ctrl-C. Aucun écrit serveur : exports et
  aperçus en base64, fix/apply renvoient le document. Export gardé :
  422 `diagnostics_bloquants` avec les diagnostics joints.
- **Assets** (spec §6) : référencés par chemin relatif sous la racine
  (`--root`), résolus par le World confiné inchangé ; pas de base64
  dans le document. Conséquence assumée : un client API distant ne
  peut pas fournir d'image qu'il n'a pas déposée sous la racine.
- **Égalité prouvée** (critère spec §16 n°5) : tests d'intégration
  `crates/bin/tests/m4.rs` avec client MCP JSON-RPC réel sur les pipes
  du binaire et requêtes HTTP réelles — diagnostics/score/pages
  identiques au octet près (valeurs JSON) en CLI, MCP et API sur le
  rapport défectueux (26,1 mm, score 75), l'exemple complet (100) et
  le corpus combiné (fix avant/après et changements identiques).
  Sécurité testée : 401 sans/mauvais jeton, 413 corps trop gros,
  422 export bloqué, chemin MCP hors espace refusé, refus de
  démarrage hors localhost sans jeton. Démo reproductible :
  `scripts/demo-m4.sh` (journal `dist/demo-m4.log`).
- **Dépendances nouvelles**, versions épinglées exactes : `rmcp
  =3.16.0` (Apache-2.0), `axum =0.8.9` (MIT), `tokio =1.54.2` (MIT) ;
  transitives hyper/tower/schemars/uuid MIT ou Apache-2.0. Audit des
  367 paquets du lockfile : licences toutes permissives compatibles
  Apache-2.0 (MIT, Apache-2.0, BSD, Zlib, Unicode-3.0, Unlicense,
  0BSD/CC0 en alternative ; une alternative LGPL-2.1 non retenue).
- Tests : 34 tests Cargo (25 M3 + 3 intégration M4 + 6 unitaires
  service/mcp/api), CI verte, démos M1/M2/M3/M4 rejouées vertes sur
  le binaire release final.


## Fait (M4.5 typographie fine)

Périmètre : section M4.5 de l'audit de couverture
(`../../COUVERTURE-60.md`, gain projeté +16,25 points pondérés, à
confirmer en rejouant l'audit). Décisions et limites d'arbitrage dans
[DECISIONS.md](DECISIONS.md).

- **Modèle + schéma** `pagette/0.1` (source unique, MCP/API en
  héritent) : paragraphe `align` (left/center/right/**justify**,
  défaut justifié comme le rendu historique), `line_spacing`
  (multiple façon Word), `space_before_pt`/`space_after_pt`,
  `indent_left_mm`/`indent_right_mm` (négatifs acceptés),
  `first_line_indent_mm`, `hanging_indent_mm` (exclusifs),
  `tab_stops` (position mm depuis le bord de la zone de texte,
  alignement left/center/right/decimal, points de conduite
  none/dot/hyphen/underscore) ; run `underline`, `strikethrough`,
  `small_caps`, `color`, `highlight`, `size_pt`, `font`.
  Validation localisée par chemin JSON (bornes, énumérations, taquets
  triés, couleurs `#rrggbb`, `sup`/`sub` exclusifs). Patches dédiés
  `set_paragraph_format` / `set_run_format` (13 opérations au total ;
  fusion, `null`/`false` retire le champ).
- **Backend Typst** : justification/alignements, `leading` depuis le
  multiple (simple ≈ 1,2 em), espaces avant/après à sémantique Word
  (compensation de boîte de ligne mesurée), retraits en `pad`,
  première ligne en espace initiale (`par(first-line-indent)`
  inopérant dans un block isolé, vérifié), suspendu natif
  `hanging-indent`, tabulations calculées par mesure des segments en
  `context` (prochain taquet au-delà de la position courante, défaut
  12,7 mm), souligné/barré/petites capitales/surlignage/couleur/
  taille/police par run. Sans champ de format, génération historique
  inchangée : zéro régression géométrique sur les documents M1-M4.
- **Diagnostics étendus** : `CONTRAST_TOO_LOW` couvre les couleurs de
  run contre leur fond effectif (surlignage, en-tête de tableau,
  encadré, blanc), seuil WCAG AA 4,5:1 et 3:1 en grand texte, patch
  suggéré ; `FONT_MISSING` couvre les polices de run, localisé au
  bloc (`scope: run`) ; `TEXT_OVERFLOW` tient compte du retrait
  droit. Catalogue régénéré (`docs/DIAGNOSTICS.md`).
- **DOCX natif** : `jc` (both/left/center/right), `spacing`
  (before/after/line+lineRule auto), `ind`
  (left/right/firstLine/hanging, négatifs compris), `tabs`
  (val/leader/pos) et `<w:tab/>`, rPr complet par run (`rFonts`,
  `smallCaps`, `strike`, `color`, `sz`/`szCs`, `u`, ombrage `shd`
  pour le surlignage couleur libre), ordre OOXML CT_PPr/CT_RPr
  respecté et testé. Alignement `justify` aussi en colonne/cellule
  de tableau.
- **Exemple** `examples/typographie.json` : toutes les
  fonctionnalités sur une page, score 100 zéro diagnostic, géométrie
  assertée (retrait x=30 mm, centré 105 mm, suspendu 24 mm, taquet
  droit 150 mm, virgules décimales alignées), aussi exposé en
  ressource MCP `pagette://examples/typographie` (6 ressources).
- **Preuves** : 12 tests Cargo nouveaux (core validation/patches/
  contraste/police, backend génération + géométrie mesurée, DOCX
  structurel, binaire exemple+schéma+patches), 46 tests au total, CI
  verte (fmt, clippy `-D warnings`). Démo assertée
  `scripts/demo-m45.sh` : audit/géométrie, assertions OOXML,
  diagnostics contraste/police localisés, patches, égalité stricte
  CLI/MCP/API sur l'exemple, conversion LibreOffice 24.2.7 du DOCX
  (1 page comme Typst, texte et tabulations présents). Démos
  M1-M4 rejouées vertes sur le binaire release final. Word réel
  toujours non vérifié.


## Fait (M4.6 listes et tableaux pro)

Périmètre : section M4.6 de l'audit de couverture
(`../../COUVERTURE-60.md`, gain projeté +9,50 points pondérés, à
confirmer en rejouant l'audit). Décisions et limites d'arbitrage dans
[DECISIONS.md](DECISIONS.md).

- **Modèle + schéma** `pagette/0.1` (source unique, MCP/API en
  héritent) : liste `numbering`/`levels` (10 formats : decimal,
  lower/upper alpha, lower/upper roman, suffixe `.` ou `)`),
  `multilevel`, `start`, `continue`/`continue_from`, `checklist` et
  `checked` par item ; tableau `style`
  (grid/banded/minimal/plain), `header_row`, `banded_rows`,
  `total_row`, `vertical_align`, `borders` (single/dashed/dotted/
  none, par côté, inside_h/inside_v) ; colonne et cellule
  `vertical_align`/`background`, cellule `borders` et `blocks`
  (contenu riche : paragraph, list, image, table, callout).
  Validation localisée par chemin JSON (exclusivités, cible de
  reprise antérieure et numérotée, format hérité, grille exacte avec
  rowspan, types refusés en cellule). Patches dédiés
  `set_list_format` / `set_table_format` / `set_cell_format` /
  `set_list_item_checked` (17 opérations au total) ; blocs de
  cellule adressables par toutes les opérations existantes.
- **Backend Typst** : `#enum` avec motif par profondeur
  (`1.`, `1.a)`, `1.a)i.` vérifiés sur le PDF), départ effectif et
  reprise résolus dans le modèle, cases `☑`/`☐` à interlignes
  réguliers mesurés ; tableaux pro en bordures/fonds/alignements par
  cellule (présentation résolue dans le modèle, partagée avec DOCX
  et audit), alignement vertical centré/bas mesuré sur la géométrie,
  contenu riche attribué dans l'emprise de la cellule. Sans champ
  M4.6, génération historique inchangée : zéro régression sur les
  documents M1-M4.5.
- **Diagnostics étendus** : aucun nouveau code (catalogue : 17,
  régénéré). Débordements tableau/image/texte jugés sur la largeur
  utile héritée (colonne, cellule) ; `CONTRAST_TOO_LOW` sur la
  présentation effective des cellules et les fonds explicites
  (paire `cell_background`), blocs internes compris. Parité
  historique conservée : débordement du rapport défectueux 26,1 mm,
  score 75.
- **DOCX natif** : `numbering.xml` dédié par liste pro
  (decimal/lowerLetter/upperLetter/lowerRoman/upperRoman, `lvlText`
  multi-niveaux, `lvlRestart`), `startOverride` pour le départ,
  reprise par même `numId` (convention Word), cases en symboles de
  liste `☐`/`☑` (Segoe UI Symbol) ; `tblStyle`
  TableGrid/PagetteBanded/PagetteMinimal/PagettePlain définis dans
  `styles.xml` (formatage conditionnel firstRow/band1Horz/lastRow),
  `tblLook`, `tblBorders`, et mise en forme directe par cellule
  (`tcBorders`, `shd`, `vAlign`) pour un rendu LibreOffice fidèle ;
  contenu riche exporté récursivement, tableau imbriqué compris.
- **Exemple** `examples/listes-tableaux.json` : formats alpha,
  départ à 4 et reprise à 7, multi-niveaux, romains, checklist
  imbriquée, tableau banded (titre, zébrage, total, centré
  vertical, paragraphe/liste/image/tableau en cellule, fond et
  bordure déclarés), minimal et plain — 2 pages, score 100 zéro
  diagnostic, géométrie assertée, aussi exposé en ressource MCP
  `pagette://examples/listes-tableaux` (7 ressources).
- **Preuves** : 13 tests Cargo nouveaux (core modèle/validation/
  patches/contraste, backend génération + géométrie + diagnostics
  imbriqués, DOCX structurel, binaire exemple+schéma+patches),
  59 tests au total, CI verte (fmt, clippy `-D warnings`). Démo
  assertée `scripts/demo-m46.sh` : audit/géométrie, texte PDF
  (a), 4./7., 1.a), romains, cases), assertions OOXML, diagnostics
  fond explicite et débordement imbriqué, patches, égalité stricte
  CLI/MCP/API et ressource MCP, conversion LibreOffice 24.2.7 du
  DOCX (2 pages comme Typst, reprise et cases présentes). Démos
  M1-M4.5 rejouées vertes sur le binaire release final. Word réel
  toujours non vérifié.

## Fait (M4.7 références)

Périmètre : section M4.7 de l'audit de couverture
(`../../COUVERTURE-60.md`, gain projeté +9,50 points pondérés, à
confirmer en rejouant l'audit) — notes de bas de page/fin, légendes
numérotées, table des figures, renvois texte/page ; table des
tableaux livrée avec. Bibliographie/citations et index restent hors
jalon. Décisions et limites d'arbitrage dans
[DECISIONS.md](DECISIONS.md).

- **Modèle + schéma** `pagette/0.1` (source unique, MCP/API en
  héritent) : run `footnote`/`endnote` (`{text}` ou `{runs}`),
  `cross_ref {target, kind: label|text|page|label_page}` (texte
  généré, exclusif avec `link`) ; image et tableau `caption`,
  `caption_numbered`, `caption_label` (étiquette personnalisée,
  compteur propre), `caption_position` ; blocs `caption_list`
  (figures/tables, instantané `entries` optionnel) et `endnotes`.
  Validation localisée par chemin JSON (note vide/imbriquée, lien
  dans une note, renvoi à texte non vide, position de légende).
  Patches dédiés `set_caption` / `set_note` / `set_cross_ref`
  (20 opérations au total ; `null` retire).
- **Backend Typst** : notes de bas de page natives en bas de page
  (numérotation continue, y compris depuis liste et cellule de
  tableau), notes de fin en marqueurs romains minuscules regroupées
  au bloc `endnotes` ou en fin de document, légendes numérotées
  résolues dans le modèle (« Figure 1 — … », « Tableau 1 » au-dessus,
  étiquette personnalisée), tables des figures/tableaux générées
  avec pages du rendu et points de conduite, renvois résolus
  (page par étiquette Typst). Étiquette posée sur tout bloc visé :
  un lien interne vers un non-titre ne fait plus échouer la
  compilation (défaut préexistant corrigé). Sans champ M4.7,
  génération historique inchangée.
- **Diagnostics étendus** : aucun nouveau code (catalogue : 17,
  régénéré). `LINK_BROKEN` couvre les renvois cassés (cible absente,
  non numérotée, sans texte ; rendu « ? » visible, jamais d'échec
  moteur) ; `TOC_STALE` couvre les instantanés de tables des
  figures/tableaux. Zones de notes de bas de page mesurées à part
  (`inspect` → `notes`, emprise en bas de page), hors lignes du
  bloc porteur : note longue repliée sans faux positif.
- **DOCX natif** : `footnotes.xml` et `endnotes.xml` natifs
  (séparateurs Word, styles Footnote/Endnote Text et Reference,
  `footnotePr`/`endnotePr` de section, relations et types de
  contenu déclarés), légendes en style Caption avec champs `SEQ`
  par étiquette, renvois en champs `REF`/`PAGEREF` vers signets
  `_Ref…`/`_Toc…` en lien interne, tables en champ `TOC \c` et
  style Table of Figures. Conversion LibreOffice 24.2.7 vérifiée :
  notes en bas de leur page, notes de fin en fin de document,
  renvois et légendes résolus (pagination 4 pages contre 2 Typst :
  police substituée et page de notes de fin dédiée).
- **Exemple** `examples/references.json` : notes de bas de page
  (paragraphe, liste, cellule), notes de fin, Figure 1, Schéma 1
  (étiquette personnalisée), Tableau 1 et 2, tables des figures et
  des tableaux, renvois des quatre kinds — 2 pages, score 100 zéro
  diagnostic, aussi exposé en ressource MCP
  `pagette://examples/references` (8 ressources).
- **Preuves** : 10 tests Cargo nouveaux (core résolution/
  validation/patches/diagnostics, backend génération + géométrie
  des notes + renvoi cassé + note longue, DOCX structurel, binaire
  exemple+schéma+patches), 69 tests au total, CI verte (fmt,
  clippy `-D warnings`). Démo assertée `scripts/demo-m47.sh` :
  audit/géométrie/notes, texte PDF, assertions OOXML, diagnostics
  renvoi cassé et table périmée, patches, égalité stricte
  CLI/MCP/API et ressource MCP, conversion LibreOffice. Démos
  M1-M4.6 rejouées vertes sur le binaire release final. Word réel
  toujours non vérifié.

## Fait (M4.8 champs, variables, publipostage)

Périmètre : section M4.8 de l'audit de couverture
(`../../COUVERTURE-60.md`, gain projeté +7,25 points pondérés, à
confirmer en rejouant l'audit) — champs date/titre dans le corps,
variables insérables, publipostage JSON/CSV ; champs calculés et
conditionnels de la même famille livrés avec, étiquettes/enveloppes
hors jalon. Décisions et limites d'arbitrage dans
[DECISIONS.md](DECISIONS.md).

- **Modèle + schéma** `pagette/0.1` (source unique, MCP/API en
  héritent) : `variables[]` typées (text, number, integer, boolean,
  date, time, datetime, currency ; required, défaut vérifié, format,
  locale explicite fr-FR/fr-BJ/en-US/en-GB/de-DE/es-ES, monnaie
  explicite, décimales, bornes, longueurs, choix, étiquettes
  booléennes, `expression` calculée) et `values{}` ; placeholders
  `{{nom}}` partout où il y a du texte (métadonnées, en-tête/pied,
  titres, runs, listes, cellules, légendes, notes, alt), surcharge
  `{{nom|format=…,locale=…}}`, échappement `\{{`, intégrés
  `{{@date}}`/`{{@title}}`/… ; run `field` (page, pages, date, time,
  datetime, title, author, subject, keywords, variable, merge_field,
  if) ; `condition` sur tout bloc. Validation localisée par chemin
  JSON (déclarations, valeurs typées, syntaxe des placeholders,
  champs, conditions, opérandes d'expression déclarés). Patches
  `set_variables`/`set_values`/`set_field` (23 opérations).
- **Résolution unique dans le noyau** (`fields.rs`), partagée audit/
  PDF/DOCX, idempotente : substitution en une passe, valeurs toujours
  du texte échappé (hostile prouvé Typst + OOXML), formats localisés
  maison (dates avec jour de semaine, groupement, monnaie, pourcent,
  booléens), calculées en ordre de dépendance (cycle/division par
  zéro localisés), condition fausse = bloc retiré, non résolue =
  conservé + diagnostic. Sans variable ni champ, génération
  historique inchangée.
- **Diagnostics** : nouveau code `VARIABLE_UNRESOLVED` (erreur,
  catalogue : 18, régénéré, fixture défectueuse/corrigée au corpus) —
  manquante, type incorrect, format incompatible, placeholder
  malformé, expression/condition en échec, localisés bloc/chemin,
  export bloqué, jamais de `{{…}}` silencieux en document propre.
- **DOCX natif** : champs Word réels PAGE/NUMPAGES/DATE/TIME/TITLE/
  AUTHOR/SUBJECT/KEYWORDS/DOCVARIABLE/MERGEFIELD/IF, résultats
  pré-remplis depuis la résolution (même texte que le PDF),
  `w:docVars` dans settings.xml (calculées comprises). Le modèle
  exporté directement garde ses champs ; le publipostage livre des
  documents résolus prêts à imprimer (décision journalisée).
- **Publipostage** `merge` via pagette-service, trois modes égaux :
  CLI `pagette merge modèle enregistrements.json|csv`, MCP
  `document_merge` (12 outils, ressource exemple, 9 ressources), API
  `POST /v1/merge` (base64/documents inline, aucun écrit serveur).
  JSON strict ou CSV RFC 4180 converti typé (délimiteur détecté,
  nombres fr, oui/non, dates jj/mm/aaaa) ; modes separate (N
  documents pdf/docx/json) et combined (multi-sections, références
  remappées) ; export gardé par enregistrement avec rapport complet
  (ok, score, pages, diagnostics, erreurs localisées, champs
  inconnus), défectueux bloqué/exclu sans arrêter les autres,
  `force` sans déroger à la validation. Limites : 200
  enregistrements, CSV 2 Mio, fichier 4 Mio, 200 champs, valeurs
  10 000 caractères, 200 variables.
- **Exemple** `examples/publipostage.json` (+ enregistrements
  `.json`/`.csv`) : 12 variables dont 2 calculées, tous les champs,
  conditions vraie et fausse — score 100 zéro diagnostic, aussi
  exposé en ressource MCP `pagette://examples/publipostage`.
- **Preuves** : 18 tests Cargo nouveaux (core formats/coercion/
  résolution hostile/expressions/conditions/enregistrements/
  validation/patches, backend exemple + hostile + manquante +
  champs corps, DOCX champs natifs + docVars + injection échappée,
  service rapport/limites/combined, binaire CLI merge + schéma),
  87 tests au total, CI verte (fmt, clippy `-D warnings`). Démo assertée
  `scripts/demo-m48.sh` : audit/export modèle, fusion JSON separate
  et CSV combined, défectueux gardés un par un, limites, patches,
  égalité CLI/MCP/API des rapports, conversion LibreOffice du
  modèle et d'un document fusionné. Démos M1-M4.7 rejouées vertes
  sur le binaire release final. Word réel toujours non vérifié.

## Fait (M5 préparation de release, locale uniquement)

Périmètre : préparer la v0.1.0 sans rien publier — aucun dépôt GitHub,
aucun compte, aucun push. La publication reste le geste du mainteneur
(`docs/PUBLICATION.md` : étapes exactes, vérifications préalables dont
le nom « pagette » sur GitHub/crates.io/npm/PyPI et la marque, **non
vérifiés par API officielle à ce jour**). Couverture rejouée après
M4.5-M4.8 : **64,5 % pondéré**, seuil de 60 % du mainteneur franchi
(`../../COUVERTURE-60.md`).

- **Incohérence schéma corrigée** : l'énumération `diagnostic.code` du
  schéma `pagette/0.1` ne contenait pas `VARIABLE_UNRESOLVED` alors que
  le moteur l'émet. Ajouté (18 codes) et verrouillé par deux tests
  (`schema_diagnostic_codes_match_catalogue`,
  `schema_patch_operations_match_engine`) : schéma == catalogue émis,
  même ordre, et opérations de patch schéma == moteur.
- **`SKILL.md`** à la racine : installation, boucle
  créer→auditer→corriger→exporter, recette rapport 5 pages, schéma,
  23 patches, 18 diagnostics, publipostage, MCP, API, limites honnêtes,
  dépannage. Acceptation spec §16 simulée localement et assertée par
  `scripts/acceptance-skill.sh` : agent ne disposant que du SKILL.md et
  du binaire, rapport 5 pages sommaire/tableau/image score 100,
  débordement de 26,2 mm diagnostiqué, export bloqué (exit 2) puis
  autorisé après `fix --safe`, parité CLI/MCP/API des diagnostics,
  mesures réelles. Critère Word : prouvé sous LibreOffice seulement,
  Word réel rapporté non vérifié, pas simulé.
- **README public** réécrit (présentation, installation depuis les
  sources en attendant les binaires, exemples CLI/MCP/API copiables,
  couverture 64,5 % avec méthode, limites, licence, contribution) +
  `CONTRIBUTING.md`, notes de release `docs/RELEASE-NOTES-v0.1.md`.
- **Corpus doré** `corpus/` : 7 documents (rapport 5 pages, lettre,
  cours, devis/facture en publipostage JSON+CSV, mémoire
  notes/références, CV, affiche A5), données fictives annoncées, tous
  score 100 zéro diagnostic, PDF+DOCX vérifiés (pages, intégrité
  ZIP/OOXML), DOCX ouverts sous LibreOffice 24.2.7 (pagination LO :
  identique pour rapport/lettre/devis/CV/affiche, +1 page cours et
  mémoire, police substituée). Régénération assertée :
  `scripts/corpus.sh`.
- **Fuzzing borné** `scripts/fuzz.sh`, graine fixe 20261220 :
  **421 cas** (JSON malformé 149, documents hostiles 112, patches
  invalides 125, publipostage hostile 27, documents extrêmes 7, MCP
  malformé 1), aucun panic, erreurs structurées (384 exit 3, 23 exit 0,
  11 exit 2, 3 exit 4 dont le MCP sans initialize), cas le plus lent
  2,9 s (document de 5 000 blocs, dans le budget), timeout 15 s/cas.
- **Licences/SBOM** : cargo-deny et cargo-audit **absents** localement
  (vérifié, aucune installation système) ; équivalent documenté
  `scripts/audit-licences.py` rejouant l'audit M4 sur le lockfile
  (367 paquets, expressions SPDX évaluées, aucune licence copyleft
  retenue, une alternative LGPL-2.1 en OR non retenue), SBOM CycloneDX
  1.5 émis, `deny.toml` préparé pour cargo-deny en CI. cargo-audit
  (base RustSec, réseau) reste une étape CI/release.
- **Release locale** `scripts/release-local.sh` : build release hors
  ligne (`--locked --offline`), archive
  `pagette-0.1.0-x86_64-unknown-linux-gnu.tar.gz` (binaire, SKILL.md,
  README, LICENSE, corpus, exemples, diagnostics, notes, SBOM),
  empreintes SHA-256 vérifiées (`SHA256SUMS`). Empaquetage partagé
  `scripts/package-release.py` avec le workflow GitHub Actions de
  release préparé (tag `v*` → Linux/macOS Intel+Apple Silicon/Windows,
  empreintes agrégées, release avec notes préparées), inactif sans
  dépôt ; CI GitHub préparée (tests + preuves corpus/fuzz/acceptation).
- **Non-régression** : CI locale verte (fmt, clippy `-D warnings`,
  **89 tests**, licences), démos M1-M4.8 rejouées vertes sur le binaire
  release M5, corpus/fuzz/acceptation verts. Binaire inchangé :
  58 702 936 octets (56,0 Mio) ; démarrage doctor médiane 10 ms,
  audit rapport 5 pages 45 ms, export PDF+DOCX 56 ms (acceptation,
  machine partagée).

## Différé, explicitement

- **Word réel** : ouverture vérifiée sous LibreOffice seulement ; Word
  (champ TOC régénéré, colonnes, PAGEREF) reste à confirmer sur Office.
- **MCP Streamable HTTP** : stdio seulement en v0.1 ; le transport
  HTTP du SDK rmcp pourra être branché sur `serve` plus tard.
- **TLS API** : non inclus, reverse proxy attendu devant `serve`.
- **Assets base64 via API/MCP** : chemins bornés sous la racine
  seulement (spec §6) ; un envoi d'assets borné reste à concevoir si
  un usage distant réel le demande.
- **Interopérabilité MCP multi-clients** : prouvée par client JSON-RPC
  réel et le SDK officiel ; pas encore testée dans Claude Code/Cursor
  réels (configuration copiable dans le README).
- **Publication** : dépôt GitHub, binaires multi-OS par la CI, annonce —
  geste du mainteneur avec son compte, étapes et vérifications préalables
  (nom pagette sur les registres et marque non vérifiés) dans
  `docs/PUBLICATION.md`. Tout le reste de M5 est fait en local.
- Choix assumés : CLI parsé à la main (pas de clap), schéma JSON écrit à
  la main (schemars seulement transitif via rmcp), DOCX OOXML direct
  (pas de docx-rs), MCP implémenté sans les macros rmcp (schémas
  d'outils dérivés de la source unique) — moins de dépendances directes ;
  à réévaluer si la surface grandit.

## Limites connues

- Bbox texte approximative en Y (ligne de base, hauteur = corps), héritée du
  spike S0 ; X et largeurs sont exacts, c'est ce que les diagnostics M1
  utilisent.
- Marqueurs de liste non attribués (span détaché) : la bbox d'une liste
  exclut le retrait des puces.
- Le message de diagnostic utilise la virgule française (« 26,1 mm ») là où
  le prototype affichait « 26.1 mm » ; les valeurs JSON sont identiques.
- L'exemple de parité porte encore `docengine/0.1` : accepté en lecture,
  migré en `pagette/0.1` à la première écriture (fix/apply).
- Polices : seules les familles embarquées typst-assets sont disponibles
  (Libertinus Serif, New Computer Modern, New Computer Modern Math,
  DejaVu Sans Mono). Une autre police est signalée par `FONT_MISSING`,
  un caractère non couvert par `GLYPH_MISSING` ; embarquer une police
  fournie par l'utilisateur reste à concevoir.
- `COLUMN_IMBALANCE` ne juge que la dernière page du bloc/section, écart
  > 15 mm et > 35 % ; `WIDOW_ORPHAN_LINES` ne juge que les paragraphes
  (pas les listes/encadrés) ; `IMAGE_LOW_RESOLUTION` seuil 150 dpi,
  WebP limité à VP8X. Détail dans `docs/DIAGNOSTICS.md`.

- DOCX : la pagination est recalculée par Word/LibreOffice avec ses
  polices (Libertinus Serif absent de la machine de test : substitution
  sans-serif plus large) ; l'audit géométrique reste celui du rendu
  Typst, la pagination DOCX n'est pas auditée. Les numéros pré-remplis du
  sommaire sont les pages Typst jusqu'à régénération du champ. Écart
  constaté : LibreOffice envoie le contenu suivant une section colonnes
  sur la page suivante dans l'exemple complet (3 pages contre 2) et la
  fixture column-imbalance (2 contre 1) ; rapport et 15/16 fixtures à
  pagination identique. Colonnes imbriquées dans des colonnes : flux
  séquentiel dans la colonne parente. Image SVG référencée telle quelle
  (Word moderne seulement, pas de repli PNG). Police du thème nommée
  mais non embarquée dans le DOCX.

- Typographie fine (M4.5) : interligne multiple seulement (pas de
  valeur exacte en points ni d'« au moins ») ; souligné/barré simples
  (pas de variantes double/pointillé) ; espaces adjacents fusionnés au
  maximum côté Typst, additionnés côté Word ; tabulations conçues pour
  les lignes courtes — un segment qui se replie clampe le saut à 0
  (l'audit signale le dépassement réel) ; taille de run arrondie au
  demi-point en DOCX ; police de run limitée aux familles embarquées
  côté PDF (nommée telle quelle en DOCX, substitution Word possible).
  Détail et raisons dans [DECISIONS.md](DECISIONS.md).
- Listes et tableaux pro (M4.6) : bordure `double` non supportée
  (Typst ne la rend pas fidèlement en cellule) ; cases à cocher en
  symbole de liste, pas en contrôle de formulaire Word (cocher =
  changer le style de liste du paragraphe) ; mise en forme directe
  des cellules doublant le style de tableau (un changement de style
  ultérieur dans Word ne prime pas dessus) ; titres, sommaires,
  colonnes et sauts refusés en cellule ; contraste de fond explicite
  signalé avec correction suggérée mais sans patch automatique ;
  débordement de texte en cellule jugé par largeur de ligne contre
  largeur utile (marqueurs de liste détachés, cas limites moins
  précis). Détail et raisons dans [DECISIONS.md](DECISIONS.md).
- Références (M4.7) : numérotation des notes continue sur tout le
  document (pas de redémarrage par section/page) ; notes sans lien
  ni renvoi (relations DOCX) ; titre du bloc `endnotes` rendu en PDF
  seulement, Word place les notes de fin nativement ; étiquette de
  légende personnalisée : identifiant SEQ sans accent ni espace
  (deux étiquettes qui se replient sur le même identifiant
  partagent le compteur Word) ; renvoi `page` vers un bloc sans
  élément étiquetable = page de la métadonnée maintenue avec lui ;
  légende de tableau sous le tableau non maintenue avec lui ;
  bibliographie, citations et index hors jalon. Détail et raisons
  dans [DECISIONS.md](DECISIONS.md).
- Champs et publipostage (M4.8) : date/heure sans instantané ni
  `now` figé = horloge système en UTC (pas de base de fuseaux,
  heure murale jamais convertie) ; locales d'affichage limitées aux
  six déclarées et monnaies aux huit codes du schéma ; IF Word
  seulement pour eq/ne/gt/gte/lt/lte (autres opérateurs : résultat
  résolu en texte) ; MERGEFIELD sans source de données Word attachée
  (le publipostage pagette résout lui-même) ; expressions sur noms
  sans espace et variables numériques seulement ; étiquettes et
  enveloppes hors jalon. Détail et raisons dans
  [DECISIONS.md](DECISIONS.md).
- MCP/API : le timeout API répond 504 mais le travail CPU déjà lancé
  finit en arrière-plan (permit libéré à sa fin) ; la concurrence pleine
  répond 429 sans file d'attente. `isError` MCP est vrai dès qu'un
  diagnostic bloquant subsiste, le payload complet reste en
  `structuredContent`. L'audit API/MCP d'un document inline résout ses
  assets sous `--root`, pas sous le dossier du document (il n'y en a pas).

## Mesures (2026-12-20, machine partagée 1,5 CPU, binaire release, médianes)

| Mesure | Réel M4.8 (jalon antérieur si non re-mesuré) | Cible spec §12 |
|---|---|---|
| Taille du binaire | 58 702 936 octets (56,0 Mio, 58,7 Mo décimaux, +982 Ko vs M4.7) | < 60 Mo |
| Démarrage (`doctor`, médiane n=5) | 11 ms | < 100 ms |
| Validation document 20 pages (n=5) | 4 ms | < 200 ms |
| Audit complet 20 pages (n=5) | 173 ms | < 2 s |
| Export PDF 20 pages, audit inclus (n=3) | 202 ms | < 2 s |
| Mémoire RSS max, audit 20 pages | ~65 Mio | < 512 Mo |
| Audit rapport défectueux 3 pages CLI (médiane mur n=7) | 54 ms mur, 46 ms moteur (machine chargée, load ~4) | — |
| Audit exemple listes-tableaux 2 pages CLI (médiane mur n=7) | 55 ms mur, 48 ms moteur | — |
| Audit exemple références 2 pages CLI (médiane mur n=7) | 57 ms mur, 50 ms moteur | — |
| Audit exemple typographie 1 page CLI (n=7, machine chargée) | ~117 ms mur, ~99 ms moteur | — |
| Démarrage MCP + `initialize` (démo M4) | 4 ms | — |
| Audit API rapport défectueux, latence médiane n=5 | 22 ms | — |
| Audit exemple complet 2 pages (n=5) | 55 ms | — |
| Fix corpus combiné, boucle + re-audit (n=5) | 103 ms | — |
| Export DOCX exemple complet, audit inclus (n=5) | 55 ms | — |
| Export PDF+DOCX rapport 3 pages (n=5) | 44 ms | — |
| DOCX exemple complet / rapport | 52 Ko / 25 Ko (non compressés) | — |
| Audit exemple publipostage 1 page CLI (médiane mur n=7) | 113 ms mur, score 100 (machine partagée chargée) | — |
| Fusion separate 3 enregistrements PDF+DOCX+JSON (médiane mur n=5) | 316 ms, soit ~105 ms/enregistrement audité et exporté | — |
| Fusion combined 3 enregistrements PDF+DOCX+JSON (médiane mur n=5) | 369 ms, soit ~123 ms/enregistrement, document combiné 3 pages | — |

M1 mesurait 51 Mio, audit 3 pages 36 ms, audit 21 pages 161 ms : le
catalogue complet coûte ~10 ms sur un petit document (lignes, polices,
contenu par page), sans changer l'ordre de grandeur. M3 ajoute ~58 Ko de
code au binaire. M4 (rmcp + axum + tokio) ajoute ~3,4 Mo : 57,1 Mo
décimaux, toujours sous la cible de 60 Mo, sans levier d'amaigrissement
appliqué (features déjà minimales ; leviers possibles si besoin :
`panic=abort`, LTO fat, retrait de typst-render). L'audit API (22 ms)
est plus rapide que l'audit CLI (41 ms) : pas de démarrage de processus.
Démonstrations reproductibles : `scripts/demo.sh` (parité),
`scripts/demo-m2.sh` (catalogue), `scripts/demo-m3.sh` (DOCX +
conversion LibreOffice du corpus), `scripts/demo-m4.sh` (MCP + API,
égalité et sécurité), `scripts/demo-m45.sh` (typographie fine :
géométrie, OOXML, LibreOffice, égalité CLI/MCP/API) et
`scripts/demo-m46.sh` (listes et tableaux pro : numérotation, cases,
styles, OOXML, LibreOffice, égalité CLI/MCP/API) et
`scripts/demo-m47.sh` (références : notes, légendes numérotées,
tables, renvois, OOXML, LibreOffice, égalité CLI/MCP/API) et
`scripts/demo-m48.sh` (champs/publipostage : variables typées et
calculées, fusion JSON/CSV gardée par enregistrement, limites,
égalité CLI/MCP/API, LibreOffice), toutes rejouées vertes sur le
binaire release M4.8. Tests : 87 tests Cargo (69 M4.7 + 18 M4.8),
fmt et clippy `-D warnings` verts via `scripts/ci.sh`. M4.8 ajoute
~982 Ko au binaire (58,7 Mo décimaux, toujours sous la cible de
60 Mo) et aucune dépendance. Les temps M4.8 ci-dessus sont des
médianes mur sur machine partagée chargée : ils bornent le coût par
enregistrement, sans prétendre à une mesure de laboratoire.
