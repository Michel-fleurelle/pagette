# Catalogue de diagnostics pagette

Généré par `scripts/gen-diagnostics-doc.py` depuis `pagette diagnostics`
et les fixtures `tests/fixtures/diagnostics/` (exemples mesurés, pas simulés).
Un agent peut lister le même catalogue en JSON : `pagette diagnostics`.

Score qualité : 100 − 25 par erreur − 5 par avertissement, plancher 0.
L'export est bloqué tant qu'une erreur subsiste (`--force` pour passer outre).
★ = correction automatique sûre appliquée par `pagette fix --safe`
(boucle fix → ré-audit, sans régression).

| Code | Sévérité | Famille | ★ | Source de la mesure |
|---|---|---|---|---|
| `TABLE_OVERFLOW_X` | error | débordements | ★ | rendu |
| `TEXT_OVERFLOW` | error | débordements | ★ | rendu |
| `BLOCK_CLIPPED` | error | débordements | — | rendu |
| `HEADING_ORPHAN` | error | pagination | ★ | rendu |
| `WIDOW_ORPHAN_LINES` | warning | pagination | ★ | rendu |
| `TABLE_HEADER_NOT_REPEATED` | warning | pagination | ★ | rendu + modèle |
| `TABLE_ROW_SPLIT` | warning | pagination | ★ | rendu |
| `COLUMN_IMBALANCE` | warning | qualité | ★ | rendu |
| `PAGE_NEARLY_EMPTY` | warning | pagination | — | rendu |
| `IMAGE_TOO_LARGE` | error | débordements | ★ | rendu |
| `IMAGE_LOW_RESOLUTION` | warning | qualité | — | asset + rendu |
| `CONTRAST_TOO_LOW` | warning | qualité | — | modèle (thème + runs + fonds de cellule) |
| `FONT_MISSING` | error | qualité | — | polices embarquées |
| `GLYPH_MISSING` | error | qualité | — | polices embarquées |
| `TOC_STALE` | warning | qualité | ★ | modèle + rendu |
| `LINK_BROKEN` | warning | qualité | — | modèle |
| `VARIABLE_UNRESOLVED` | error | champs | — | modèle (variables, valeurs, conditions) |
| `BLOCK_NOT_MEASURED` | warning | moteur | — | rendu |

## TABLE_OVERFLOW_X ★

- **Sévérité** : error · **Famille** : débordements · **Mesure** : rendu
- **Résumé** : Tableau plus large que sa zone utile (page, colonne ou cellule)
- **Champs `measure`** : `overflow_mm, table_width_mm, text_width_mm, declared_columns_mm`
- **Correction** : Réduire proportionnellement les colonnes fixes (sûr) ou section paysage (suggéré)
- **Exemple mesuré** (`tests/fixtures/diagnostics/table-overflow-x-defectueux.json`) : « Le tableau « ventes » dépasse sa zone utile de 26,1 mm à droite (mesuré sur le rendu, page 1). »
  `measure` = `{"available_width_mm": 174.0, "declared_columns_mm": 200.0, "overflow_mm": 26.1, "table_width_mm": 200.2, "text_width_mm": 174.0}`

## TEXT_OVERFLOW ★

- **Sévérité** : error · **Famille** : débordements · **Mesure** : rendu
- **Résumé** : Ligne de texte qui dépasse sa zone (page, colonne ou cellule)
- **Champs `measure`** : `overflow_mm, line_width_mm, available_width_mm`
- **Correction** : Autoriser la coupure des mots longs (allow_breaks, sûr)
- **Exemple mesuré** (`tests/fixtures/diagnostics/text-overflow-defectueux.json`) : « Une ligne du bloc « alerte » dépasse sa zone de 51,4 mm (mesuré sur le rendu, page 1). »
  `measure` = `{"available_width_mm": 174.0, "line_width_mm": 221.9, "overflow_mm": 51.4}`

## BLOCK_CLIPPED

- **Sévérité** : error · **Famille** : débordements · **Mesure** : rendu
- **Résumé** : Contenu coupé par un bord de page ou de colonne
- **Champs `measure`** : `clipped_mm par côté, page_width_mm, page_height_mm`
- **Correction** : Réduire le bloc ou le déplacer (suggéré, patch fourni quand il est évident)
- **Exemple mesuré** (`tests/fixtures/diagnostics/block-clipped-defectueux.json`) : « Le bloc « img » est coupé de 41,0 mm par un bord (mesuré sur le rendu, page 2). »
  `measure` = `{"clipped_bottom_mm": 41.0, "clipped_left_mm": 0.0, "clipped_mm": 41.0, "clipped_right_mm": 0.0, "clipped_top_mm": 0.0, "page_height_mm": 297.0, "page_width_mm": 210.0}`

## HEADING_ORPHAN ★

- **Sévérité** : error · **Famille** : pagination · **Mesure** : rendu
- **Résumé** : Titre seul en bas de page, séparé de son contenu
- **Champs `measure`** : `heading_page, next_block, next_block_page`
- **Correction** : Réactiver keep_with_next ou insérer un saut avant le titre (sûr)
- **Exemple mesuré** (`tests/fixtures/diagnostics/heading-orphan-defectueux.json`) : « Le titre « s2 » est seul en bas de la page 1 ; son contenu commence page 2 (mesuré sur le rendu). »
  `measure` = `{"heading_page": 1, "keep_with_next": false, "next_block": "contenu", "next_block_page": 2}`

## WIDOW_ORPHAN_LINES ★

- **Sévérité** : warning · **Famille** : pagination · **Mesure** : rendu
- **Résumé** : Ligne isolée en haut (veuve) ou en bas (orpheline) de page
- **Champs `measure`** : `kind, lines_total, lines_on_first_page, lines_on_last_page`
- **Correction** : Réactiver widow_orphan_control, sinon keep_together (sûr)
- **Exemple mesuré** (`tests/fixtures/diagnostics/widow-orphan-lines-defectueux.json`) : « Le paragraphe « cible » laisse une ligne veuve en haut de la page 2 (8 lignes au total, mesuré sur le rendu). »
  `measure` = `{"kind": "widow", "lines_on_first_page": 7, "lines_on_last_page": 1, "lines_on_page": 1, "lines_total": 8}`

## TABLE_HEADER_NOT_REPEATED ★

- **Sévérité** : warning · **Famille** : pagination · **Mesure** : rendu + modèle
- **Résumé** : Tableau coupé entre pages sans en-tête répété
- **Champs `measure`** : `table_pages, repeat_header`
- **Correction** : Activer repeat_header (sûr)
- **Exemple mesuré** (`tests/fixtures/diagnostics/table-header-not-repeated-defectueux.json`) : « Le tableau « inventaire » est coupé entre les pages 1, 2 sans en-tête répété (mesuré sur le rendu). »
  `measure` = `{"repeat_header": false, "table_pages": [1, 2]}`

## TABLE_ROW_SPLIT ★

- **Sévérité** : warning · **Famille** : pagination · **Mesure** : rendu
- **Résumé** : Ligne de tableau coupée entre deux pages
- **Champs `measure`** : `row, pages, fragment_heights_mm`
- **Correction** : Interdire la coupure des lignes (row_breakable=false, sûr)
- **Exemple mesuré** (`tests/fixtures/diagnostics/table-row-split-defectueux.json`) : « La ligne 1 du tableau « dossiers » est coupée entre les pages 1 et 2 (mesuré sur le rendu). »
  `measure` = `{"fragment_heights_mm": [121.5, 148.3], "pages": [1, 2], "row": 0}`

## COLUMN_IMBALANCE ★

- **Sévérité** : warning · **Famille** : qualité · **Mesure** : rendu
- **Résumé** : Colonnes très déséquilibrées en fin de bloc/section
- **Champs `measure`** : `column_heights_mm, imbalance_mm, imbalance_ratio`
- **Correction** : Placer/déplacer le saut de colonne au point d'équilibre mesuré (sûr)
- **Exemple mesuré** (`tests/fixtures/diagnostics/column-imbalance-defectueux.json`) : « Les colonnes de « cols » finissent très déséquilibrées : 198,4 mm d'écart (hauteurs 46,7 / 245,1 mm, mesuré sur le rendu, page 1). »
  `measure` = `{"column_heights_mm": [46.7, 245.1], "columns": 2, "imbalance_mm": 198.4, "imbalance_ratio": 0.81}`

## PAGE_NEARLY_EMPTY

- **Sévérité** : warning · **Famille** : pagination · **Mesure** : rendu
- **Résumé** : Page presque vide, souvent un saut en trop
- **Champs `measure`** : `content_height_mm, content_ratio_percent, blocks`
- **Correction** : Retirer le saut de page en trop (suggéré, patch fourni)
- **Exemple mesuré** (`tests/fixtures/diagnostics/page-nearly-empty-defectueux.json`) : « La page 2 est presque vide (0,0 mm de contenu sur 261,0 mm, mesuré sur le rendu) ; un saut de page est probablement en trop. »
  `measure` = `{"blocks": [], "content_height_mm": 0.0, "content_ratio_percent": 0.0, "text_height_mm": 261.0}`

## IMAGE_TOO_LARGE ★

- **Sévérité** : error · **Famille** : débordements · **Mesure** : rendu
- **Résumé** : Image plus large que sa zone utile (page, colonne ou cellule)
- **Champs `measure`** : `overflow_mm, image_width_mm, text_width_mm, declared_width_mm`
- **Correction** : Réduire à la largeur utile (sûr)
- **Exemple mesuré** (`tests/fixtures/diagnostics/image-too-large-defectueux.json`) : « L'image « img » dépasse sa zone utile de 46,0 mm (mesuré sur le rendu, page 1). »
  `measure` = `{"available_width_mm": 174.0, "declared_width_mm": 220.0, "image_width_mm": 220.0, "overflow_mm": 46.0, "text_width_mm": 174.0}`

## IMAGE_LOW_RESOLUTION

- **Sévérité** : warning · **Famille** : qualité · **Mesure** : asset + rendu
- **Résumé** : Résolution effective insuffisante pour l'impression (< 150 dpi)
- **Champs `measure`** : `effective_dpi, pixel_width, pixel_height, displayed_width_mm, threshold_dpi`
- **Correction** : Réduire la taille affichée ou fournir un asset plus grand (suggéré, patch fourni)
- **Exemple mesuré** (`tests/fixtures/diagnostics/image-low-resolution-defectueux.json`) : « L'image « img » est affichée à 38,1 dpi effectifs (120×60 px pour 80,0 mm), sous le seuil d'impression de 150 dpi. »
  `measure` = `{"displayed_height_mm": 40.0, "displayed_width_mm": 80.0, "effective_dpi": 38.1, "format": "png", "pixel_height": 60, "pixel_width": 120, "threshold_dpi": 150.0}`

## CONTRAST_TOO_LOW

- **Sévérité** : warning · **Famille** : qualité · **Mesure** : modèle (thème + runs + fonds de cellule)
- **Résumé** : Contraste texte/fond sous le seuil WCAG AA (jetons du thème, couleurs de run et fonds explicites de cellule/colonne, fond effectif)
- **Champs `measure`** : `pair, foreground, background, ratio, threshold (+ size_pt, large_text pour un run)`
- **Correction** : Ajuster le jeton, la couleur de run ou le fond fautif jusqu'au seuil (suggéré, patch fourni quand adressable)
- **Exemple mesuré** (`tests/fixtures/diagnostics/contrast-too-low-defectueux.json`) : « Contraste insuffisant (muted_on_white) : #aaaaaa sur #ffffff = 2,3:1, sous le seuil WCAG AA de 4,5:1 (calculé sur le thème). »
  `measure` = `{"background": "#ffffff", "foreground": "#aaaaaa", "pair": "muted_on_white", "ratio": 2.32, "threshold": 4.5}`

## FONT_MISSING

- **Sévérité** : error · **Famille** : qualité · **Mesure** : polices embarquées
- **Résumé** : Police demandée introuvable (thème ou run), repli utilisé par le moteur
- **Champs `measure`** : `requested, available, fallback, scope (theme|run)`
- **Correction** : Choisir une police embarquée (suggéré, patch fourni)
- **Exemple mesuré** (`tests/fixtures/diagnostics/font-missing-defectueux.json`) : « La police « Police Inexistante XYZ » n'est pas embarquée ; le rendu utilise un repli du moteur, « Libertinus Serif » est proposée (mesuré sur les polices embarquées). »
  `measure` = `{"available": ["DejaVu Sans Mono", "Libertinus Serif", "New Computer Modern", "New Computer Modern Math"], "fallback": "Libertinus Serif", "requested": "Police Inexistante XYZ", "scope": "theme"}`

## GLYPH_MISSING

- **Sévérité** : error · **Famille** : qualité · **Mesure** : polices embarquées
- **Résumé** : Caractère absent de toutes les polices embarquées
- **Champs `measure`** : `character, codepoint, requested_font`
- **Correction** : Remplacer le caractère ou fournir une police qui le couvre (suggéré)
- **Exemple mesuré** (`tests/fixtures/diagnostics/glyph-missing-defectueux.json`) : « Le caractère « 漢 » (U+6F22) n'existe dans aucune police embarquée ; il sortira en blanc ou en boîte. »
  `measure` = `{"character": "漢", "codepoint": "U+6F22", "requested_font": "Libertinus Serif"}`

## TOC_STALE ★

- **Sévérité** : warning · **Famille** : qualité · **Mesure** : modèle + rendu
- **Résumé** : Instantané de sommaire ou de table des figures/tableaux divergent des titres/légendes et pages réels
- **Champs `measure`** : `expected_entries, actual_entries, mismatches (+ list_kind pour une table des légendes)`
- **Correction** : Régénérer les entrées depuis le rendu (sûr)
- **Exemple mesuré** (`tests/fixtures/diagnostics/toc-stale-defectueux.json`) : « Le sommaire « sommaire » est périmé : 3 entrée(s) divergent des titres et pages du rendu. »
  `measure` = `{"actual_entries": [{"block": "titre", "page": 1, "title": "Rapport"}, {"block": "s1", "page": 1, "title": "Résultats"}, {"block": "s2", "page": 1, "title": "Perspectives"}], "expected_entries": [{"block": "s1", "page": 9, "title": "Ancien titre"}, {"block": "s2", "page": 1, "title": "Perspectives"}], "mismatches": 3}`

## LINK_BROKEN

- **Sévérité** : warning · **Famille** : qualité · **Mesure** : modèle
- **Résumé** : Lien interne ou renvoi croisé vers une cible inexistant ou non numérotée
- **Champs `measure`** : `target (+ kind: cross_ref, ref_kind, reason pour un renvoi)`
- **Correction** : Corriger la cible, numéroter la légende visée ou retirer le lien/renvoi (suggéré)
- **Exemple mesuré** (`tests/fixtures/diagnostics/link-broken-defectueux.json`) : « Le lien interne « #section-inexistante » du bloc « p1 » ne vise aucun bloc. »
  `measure` = `{"target": "section-inexistante"}`

## VARIABLE_UNRESOLVED

- **Sévérité** : error · **Famille** : champs · **Mesure** : modèle (variables, valeurs, conditions)
- **Résumé** : Variable ou champ non résolu : requise manquante, type incorrect, format incompatible, expression ou condition en échec (M4.8)
- **Champs `measure`** : `variable, reason, expected, received, path`
- **Correction** : Fournir la valeur (values ou enregistrement), déclarer un défaut, ou corriger le type/format (suggéré)
- **Exemple mesuré** (`tests/fixtures/diagnostics/variable-unresolved-defectueux.json`) : « Variable « client » sans valeur ni défaut : fournissez-la (values, enregistrement de publipostage) ou déclarez un défaut. »
  `measure` = `{"expected": "text", "path": null, "reason": "missing", "received": null, "variable": "client"}`

## BLOCK_NOT_MEASURED

- **Sévérité** : warning · **Famille** : moteur · **Mesure** : rendu
- **Résumé** : Bloc non retrouvé dans le rendu, géométrie non vérifiée
- **Champs `measure`** : `—`
- **Correction** : Vérifier le bloc ; signaler un bug moteur si le bloc est visible
- **Exemple** : aucun document de test dédié (garde moteur).

## Limites de mesure connues

- Bbox texte : y approximatif (ligne de base − 0,8 × corps, hauteur = corps,
  spike S0) ; x et largeur sont mesurés. Tolérance TEXT_OVERFLOW de 1,2 mm
  car le texte justifié déborde mesuré jusqu'à ~0,7 mm (espace finale).
- Marqueurs de liste à Span détaché : hors bbox du bloc liste.
- `COLUMN_IMBALANCE` ne juge que la dernière page du bloc/section et exige
  un écart > 15 mm et > 35 % : les fins de texte courtes ne sont pas punies.
- `IMAGE_LOW_RESOLUTION` : seuil 150 dpi (impression) ; SVG ignoré
  (vectoriel) ; formats raster lus sans dépendance : PNG, JPEG, GIF, WebP VP8X.
- `CONTRAST_TOO_LOW` : paires de jetons du thème et couleurs de run
  (M4.5, fond effectif : surlignage, en-tête de tableau, encadré, blanc),
  seuil WCAG AA 4,5:1 (3:1 en grand texte), calculé sur le modèle
  (pas sur les pixels du rendu).
- `FONT_MISSING` : police du thème (`scope: theme`) ou d'un run
  (`scope: run`, localisée au bloc, M4.5).
- `TOC_STALE` : ne concerne que les sommaires avec instantané `entries` ;
  un sommaire automatique sans `entries` est toujours frais par construction.
- `GLYPH_MISSING` : couverture des polices embarquées uniquement ; une
  police système non embarquée n'est jamais consultée (rendu déterministe).
- `VARIABLE_UNRESOLVED` (M4.8) : mesuré sur le modèle résolu (variables,
  valeurs, défauts, expressions, conditions), localisé au bloc ou au
  chemin JSON ; bloque l'export comme toute erreur.
