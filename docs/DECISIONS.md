# Décisions — pagette

Journal des décisions non triviales, par jalon. Chaque décision dit le
choix, la raison et la limite assumée. L'état mesuré est dans
[ETAT.md](ETAT.md) ; ce fichier ne contient que des arbitrages.

## M5 — Préparation de release locale (2026-12-20)

Périmètre : tout préparer, ne rien publier. Décisions prises seul,
journalisées ici ; la publication reste le geste du mainteneur.

1. **Schéma verrouillé par test, pas par vigilance** : l'oubli de
   `VARIABLE_UNRESOLVED` dans l'énumération du schéma prouve qu'une
   liste recopiée à la main diverge. Le test compare schéma, catalogue
   détaillé et liste de codes dans le même ordre ; même verrou pour les
   23 opérations de patch. Toute divergence future casse la CI.
2. **Corpus doré aux données fictives annoncées** : sept documents
   réels d'usage (rapport, lettre, cours, devis/facture, mémoire, CV,
   affiche) plutôt que des fixtures techniques ; chaque document dit
   que ses données sont de démonstration. Pages Typst volontairement
   pas pleines à ras bord : la pagination LibreOffice/Word à police
   substituée plus large reste alors proche (rapport 5 pages des deux
   côtés, mesuré).
3. **Fuzzing borné et déterministe plutôt que campagne longue** :
   graine fixe, 421 cas ciblés sur les surfaces d'entrée réelles
   (JSON, modèle, patches, publipostage, budgets, MCP), invariant
   unique asserté (pas de panic, erreur structurée, temps borné).
   Reproductible en ~15 s dans la CI ; une campagne cargo-fuzz longue
   pourra s'y ajouter sans la remplacer.
4. **Licences sans cargo-deny** : outil absent, aucune installation
   système ; l'équivalent hors ligne évalue les expressions SPDX du
   lockfile (OR = une alternative permise suffit) et émet le SBOM
   CycloneDX. `deny.toml` prépare le contrôle cargo-deny en CI avec la
   même liste ; cargo-audit exige le réseau (base RustSec) et reste
   une étape CI/release, dit comme tel.
5. **Un seul empaquetage, local et CI** : `package-release.py` produit
   l'archive quel que soit l'OS ; la release locale et le workflow
   GitHub partagent le script, donc ce qui est prouvé en local est ce
   que la CI livrera. Le workflow refuse un tag incohérent avec la
   version du workspace.
6. **Acceptation §16 honnête sur Word** : le critère DOCX est prouvé
   sous LibreOffice et rapporté « Word réel non vérifié » dans le
   rapport d'acceptation, le README et les notes de release. Simuler
   Word aurait invalidé la preuve entière.
7. **Nom non vérifié, dit avant publication** : disponibilité de
   « pagette » (GitHub, crates.io, npm, PyPI, marque) non vérifiée par
   API officielle ; c'est l'étape 0 de `docs/PUBLICATION.md`, pas un
   acquis. Aucune distribution crates.io/npm/PyPI dans le geste v0.1
   sans décision explicite : binaires GitHub + sources.

## M4.8 — Champs, variables, publipostage (2026-12-20)

Périmètre : section M4.8 de l'audit de couverture
(`../../COUVERTURE-60.md`) — champs date/titre dans le corps, variables
insérables, publipostage JSON/CSV. Les champs calculés et conditionnels
de la même famille sont livrés avec (expressions, bloc conditionnel,
champ `if`) ; étiquettes et enveloppes restent hors jalon (le gain
projeté de l'audit ne les comptait pas).

1. **Une seule résolution dans le noyau** (`crates/core/src/fields.rs`),
   partagée par audit, PDF et DOCX : placeholders `{{nom}}` (surcharge
   `{{nom|format=long,locale=en-US}}`, échappement `\{{`, intégrés
   `{{@date}}`, `{{@title}}`…), champs de run, conditions, variables
   calculées. La résolution est destructive sur une copie et idempotente
   (instantanés conservés) : les backends résolvent avant de rendre, le
   service résout une fois pour audit + export. Les valeurs sont du
   texte, jamais du code : substitution en une passe (une valeur
   contenant `{{…}}` n'est pas re-substituée), échappement Typst et
   OOXML prouvé par tests avec valeur hostile des deux côtés.
2. **Variables typées déclarées** (`variables[]` + `values{}` au
   modèle et au schéma) : text, number, integer, boolean, date, time,
   datetime, currency ; `required` (absente sans défaut = erreur,
   optionnelle absente = vide), défaut vérifié, format et locale
   explicites (fr-FR, fr-BJ, en-US, en-GB, de-DE, es-ES ; défaut :
   langue du document), monnaie explicite requise (XOF par défaut
   d'affichage seulement), décimales, bornes, longueurs, choix.
   Un placeholder non déclaré est inféré en texte et requis
   implicitement : une faute de frappe est attrapée à l'audit.
   Formats maison sans dépendance (dates avec jour de semaine calculé,
   groupement et symboles par locale, pourcentage, étiquettes
   booléennes) : un seul code pour PDF, DOCX et audit.
3. **Champs de run** (`field`) : page, pages, date, time, datetime,
   title, author, subject, keywords, variable, merge_field, if.
   PDF : compteur Typst pour page/pages, instantané formaté pour le
   reste. DOCX : champs Word natifs PAGE/NUMPAGES/DATE/TIME/TITLE/
   AUTHOR/SUBJECT/KEYWORDS/DOCVARIABLE/MERGEFIELD/IF avec résultat
   pré-rempli depuis la résolution ; DOCVARIABLE alimentées par
   `w:docVars` dans settings.xml (calculées comprises). IF
   contains/truthy/falsy/empty sans équivalent Word direct : résultat
   résolu émis en texte (documenté). `{{@page}}` dans le corps est une
   erreur localisée (la pagination n'existe qu'au rendu) ; en
   en-tête/pied il devient `{page}`.
4. **Publipostage prêt à imprimer, pas modèle Word à source de
   données** : `merge` résout chaque enregistrement (mode Resolved :
   variable/merge_field/if deviennent du texte concret ; date/titre/
   auteur/page restent des champs natifs sûrs à régénérer). Raison :
   l'audit géométrique par enregistrement et l'identité PDF/DOCX
   exigent des valeurs connues ; un MERGEFIELD non résolu dépendrait
   d'une source de données Word absente et `updateFields` pourrait le
   vider à l'ouverture. Le modèle exporté directement, lui, garde ses
   MERGEFIELD/DOCVARIABLE natifs pour un usage Word. Modes separate
   (N documents) et combined (multi-sections, identifiants suffixés,
   références internes remappées, saut de page entre enregistrements,
   variables retirées). Export gardé par enregistrement : manquante,
   type incorrect, choix hors liste ou diagnostic erreur = rapporté
   et non exporté (exclu en combined), les autres passent ; `force`
   déroge aux diagnostics, jamais à la validation.
5. **Enregistrements JSON et CSV** : JSON liste d'objets scalaires
   (types stricts) ; CSV RFC 4180, délimiteur détecté (`;` français
   prime), conversion typée contre les déclarations (nombres
   « 1 234,56 », « 15 000 FCFA », oui/non, dates jj/mm/aaaa), cellule
   vide = absente. `id`/`_name` nomment l'enregistrement (slug de
   fichier), champs inconnus rapportés en avertissement, pas en
   erreur. Limites anti-abus : 200 enregistrements, CSV 2 Mio,
   fichier 4 Mio, 200 champs, valeurs 10 000 caractères, 200
   variables déclarées ; dépassement = erreur propre localisée.
6. **Calculées et conditions** : `expression` arithmétique sur
   variables numériques déclarées (`+ - * / %`, parenthèses, round,
   abs, floor, ceil, min, max), dépendances en ordre, cycle et
   division par zéro en erreurs localisées ; une valeur fournie pour
   une calculée est refusée, et le document résolu ne la porte pas
   dans `values` (ré-audit propre). Condition de bloc
   (`condition` sur tout bloc) : fausse = bloc retiré du rendu,
   non résolue = bloc conservé + diagnostic (jamais de disparition
   silencieuse). `record_number`/`record_count` réservés, injectés
   par la fusion.
7. **Diagnostic nouveau** `VARIABLE_UNRESOLVED` (erreur, famille
   champs, catalogue : 18 codes) : variable, raison (missing,
   type_mismatch, invalid_value, invalid_format, malformed_placeholder,
   unknown_builtin, page_placeholder, expression_error,
   condition_unresolved), attendu/reçu, chemin ou bloc localisés.
   Export bloqué tant qu'il subsiste : jamais de `{{…}}` silencieux
   dans un document propre (rendu « ? » visible en export forcé).
   Fixture défectueuse/corrigée au corpus de diagnostics.
8. **Interfaces** : CLI `merge`, MCP `document_merge` (12 outils,
   ressource exemple publipostage, 9 ressources), API `POST /v1/merge`
   (aucun écrit serveur : base64/documents inline), tous via
   `pagette-service::merge`, rapports par enregistrement identiques.
   Patches `set_variables`/`set_values`/`set_field` (23 opérations).
   `now` figé optionnel pour la reproductibilité ; sinon horloge
   système en UTC (pas de base de fuseaux embarquée, heure murale
   fournie jamais convertie) — limite assumée et documentée.

## M4.7 — Références (2026-12-20)

Périmètre : section M4.7 de l'audit de couverture
(`../../COUVERTURE-60.md`) — notes de bas de page et de fin, légendes
numérotées, table des figures, renvois texte/page. La table des
tableaux est livrée avec (même mécanisme) ; bibliographie, citations
et index restent hors jalon (audit : au-delà de M4.7).

1. **Notes ancrées au run** : `footnote`/`endnote: {text}` ou
   `{runs}` sur un run, marqueur après son texte (texte vide permis).
   Bas de page : `#footnote` natif Typst, numérotation décimale
   continue, bas de page réel ; DOCX `footnotes.xml` natif
   (séparateurs Word ids 0-2, styles FootnoteText/Reference,
   `footnotePr` pageBottom). Fin : marqueur romain minuscule,
   regroupement en fin de document — bloc `endnotes {title?}` pour
   l'emplacement PDF, ajout automatique sinon ; DOCX `endnotes.xml`
   natif (`endnotePr` docEnd/lowerRoman, Word place les notes, le
   titre du bloc n'existe qu'en PDF). Runs de note sans lien, renvoi
   ni note imbriquée (validation localisée) : les relations de
   `footnotes.xml` ne portent pas les liens du corps. Notes admises
   en paragraphe, titre, encadré, liste et cellule de tableau
   (vérifié au rendu).
2. **Légendes numérotées résolues dans le modèle**
   (`resolved_captions`, partagé PDF/DOCX/audit) : image
   `caption` historique + `caption_numbered`, `caption_label`
   (étiquette personnalisée, compteur propre comme le SEQ Word,
   implique numérotée), `caption_position` above/below (défauts :
   figure below, tableau above) ; le tableau gagne `caption`.
   Sans champ M4.7, génération historique inchangée (figure Typst
   « Fig. n » comprise) ; `caption_numbered: false` = légende libre
   sans préfixe. Rendu manuel « *Figure 1* — texte » plutôt que le
   compteur `figure` Typst : un seul numéro, identique en PDF, en
   DOCX (champ `SEQ Figure \* ARABIC`, identifiant sans espace ni
   accent) et dans l'audit. Légende de tableau au-dessus maintenue
   avec le tableau (`sticky`), image+légende en bloc non coupé.
3. **Tables des figures/tableaux** : bloc `caption_list
   {kind: figures|tables, title?, entries?}`, entrées générées
   depuis les légendes numérotées, page résolue par Typst sur
   l'étiquette du bloc, points de conduite ; DOCX champ natif
   `TOC \c "Figure"`/`"Tableau"`, style Table of Figures, entrées
   pré-remplies lien + PAGEREF. Instantané `entries` optionnel
   comme le sommaire : divergent = `TOC_STALE` (mesure `list_kind`,
   correction sûre de régénération).
4. **Renvois croisés sur run** : `cross_ref: {target, kind}` avec
   `text` vide (généré), exclusif avec `link`. Kinds : `label`
   (« Figure 3 »), `text` (texte de légende ou de titre), `page`
   (numéro seul), `label_page` (« Figure 3, page 5 »). PDF : numéro
   et texte du modèle, page par `counter(page).at(<étiquette>)`
   Typst — donc toujours la page du rendu. DOCX : champs `REF`
   (signet `_Ref…` autour de l'étiquette+SEQ ou du texte) et
   `PAGEREF` (signet principal), en lien interne, résultats
   pré-remplis ; « , page » hors du champ PAGEREF (sinon la
   régénération LibreOffice rend « Tableau 11 », constaté).
5. **Renvoi cassé = `LINK_BROKEN` étendu**, jamais d'échec de
   compilation : cible absente (`cross_ref_target_missing`), cible
   sans légende numérotée pour label/label_page
   (`cross_ref_target_not_numbered`), cible sans texte pour text
   (`cross_ref_target_without_text`) ; mesure `kind: cross_ref`,
   `ref_kind`, `reason` ; rendu « ? » visible. Catalogue : toujours
   17 codes, aucun nouveau.
6. **Étiquettes Typst pour tout bloc visé** : titre, image et
   tableau portent l'étiquette sur leur élément ; les autres blocs
   visés (lien interne ou renvoi) reçoivent une métadonnée maintenue
   (`sticky`) juste avant eux. Corrige un défaut préexistant
   constaté en M4.7 : un lien interne vers un non-titre faisait
   échouer la compilation Typst (exit 4). Limite : la page d'un
   renvoi vers un bloc sans élément étiquetable est celle de la
   métadonnée maintenue avec lui, exacte sauf saut de page forcé
   entre les deux.
7. **Géométrie des notes** : l'entrée de note Typst (élément
   `entry`, distinguée des entrées de sommaire par le type
   `FootnoteEntry`) est mesurée à part — `layout.notes` (bloc, page,
   emprise), exposée par `inspect` — hors lignes et fragments du
   bloc porteur, pour ne pas fausser veuves/orphelines ni la
   hauteur de contenu ; un clip de note reste signalé
   `BLOCK_CLIPPED`. Une page ne portant que la suite d'une note
   n'est pas « presque vide ». Note longue repliée : zéro faux
   positif, testé.
8. **Patches dédiés** `set_caption` (image/tableau), `set_note` et
   `set_cross_ref` (run adressé d'un paragraphe/titre/encadré,
   `null` retire ; poser un renvoi vide le texte et retire le lien)
   — 20 opérations. `replace_text` ne touche ni `target`, ni
   `kind`, ni les champs d'étiquette de légende.

## M4.6 — Listes et tableaux pro (2026-12-20)

Périmètre : section M4.6 de l'audit de couverture
(`../../COUVERTURE-60.md`) — formats de numérotation, démarrage et
reprise, listes à cocher, styles de tableau, bordures et fonds de
cellule, alignement vertical, ligne de titre et zébrage ; contenu
riche en cellule inclus par l'audit.

1. **Formats plats sur le bloc liste** : `numbering` (un format pour
   tous les niveaux) ou `levels` (1 à 3 formats par niveau, le
   dernier répété plus profond), exclusifs. Dix formats :
   `decimal`, `lower_alpha`, `upper_alpha`, `lower_roman`,
   `upper_roman`, chacun en suffixe `.` ou variante `_paren` `)`.
   `multilevel: true` affiche la numérotation complète (`1.a)i.`).
   Un format ou un départ implique une liste numérotée ; `ordered:
   false` explicite avec l'un d'eux est une erreur de validation.
2. **Départ et reprise résolus dans le modèle** (`resolved_lists`) :
   `start` (1–999), `continue: true` (liste numérotée précédente,
   cellules comprises, dans l'ordre du document) ou
   `continue_from: "<id>"` (cible antérieure numérotée). Format et
   `multilevel` sont hérités de la cible ; les redéclarer différents
   est une erreur localisée. Typst rend le départ effectif calculé
   (`#enum(start:)`), DOCX réutilise la même instance `numId` que la
   liste reprise — exactement le « Continuer la numérotation » de
   Word — et `startOverride` porte le départ initial. Motif Typst
   construit par profondeur : les séparateurs sont les suffixes des
   niveaux parents (`1.`, `1.a)`, `1.a)i.`), vérifié sur le PDF.
3. **Liste à cocher = symbole de liste**, pas contrôle de formulaire :
   `checklist: true`, `checked` par item (absent = décoché, forme
   canonique). Typst : marqueurs `☑` (accent) / `☐` (muted) par
   segments de même état, interlignes réguliers mesurés. DOCX : deux
   définitions de liste dédiées (`☐`/`☑`, police Segoe UI Symbol),
   chaque paragraphe choisit son instance — éditable et stable dans
   Word/LibreOffice, sans champ ni contrôle de contenu à régénérer.
   Limite assumée : cocher dans Word suppose de changer le style de
   liste du paragraphe, pas un clic sur la case.
4. **Styles de tableau prédéfinis maison** : `grid` (défaut,
   historique), `banded`, `minimal` (filets horizontaux), `plain`
   (sans bordure). Options `header_row` (défaut vrai), `banded_rows`
   (défaut : style `banded` seulement), `total_row`,
   `vertical_align` (top/center/bottom, aussi par colonne et par
   cellule). DOCX : `tblStyle` (`TableGrid`, `PagetteBanded`,
   `PagetteMinimal`, `PagettePlain` définis dans `styles.xml` avec
   formatage conditionnel firstRow/band1Horz/lastRow) **doublé** de
   mise en forme directe par cellule (`tcBorders`, `shd`, `vAlign`,
   gras/couleur) pour un rendu identique sous LibreOffice, qui
   n'applique pas fidèlement le formatage conditionnel. Limite
   assumée : changer ensuite de style dans Word ne prime pas sur la
   mise en forme directe déjà posée.
5. **Bordures `single`/`dashed`/`dotted`/`none`**, épaisseur
   0,25–6 pt (défaut 0,7), couleur `#rrggbb` (défaut accent du
   thème) : objet unique pour tous les côtés ou objet par côté
   (`top`/`right`/`bottom`/`left`, plus `inside_h`/`inside_v` au
   niveau tableau). `double` exclu : Typst ne le rend pas fidèlement
   en bordure de cellule, on ne simule pas. Priorités : cellule >
   tableau > renforts titre/total > style prédéfini. Fonds :
   cellule > ligne de titre accentuée > colonne > zébrage > total.
   Alignement vertical : cellule > colonne > tableau > top. La
   présentation effective est résolue une seule fois dans le modèle
   (`cell_presentation`) et partagée par Typst, DOCX et l'audit de
   contraste — pas de divergence possible entre moteurs.
6. **Contenu riche en cellule** : `blocks` (paragraph, list, image,
   table, callout), exclusif avec `text`/`runs`. `heading`, `toc`,
   `columns` et les sauts sont refusés en cellule : pas de sommaire
   ni de structure de page dans une cellule. Identifiants uniques
   dans tout le document, budget de blocs et profondeur existants
   appliqués, blocs internes adressables par les patches existants
   (localisation généralisée en chemin JSON complet). Quatre
   opérations dédiées s'ajoutent (17 au total) : `set_list_format`,
   `set_table_format`, `set_cell_format` (`row: -1` = en-tête),
   `set_list_item_checked` (item par chemin d'indices).
7. **Diagnostics étendus, aucun nouveau code** (catalogue : 17) :
   débordements de tableau/image/texte jugés sur la largeur utile
   héritée (colonne, cellule fusionnée moins marges internes) et non
   plus seulement la page ; `CONTRAST_TOO_LOW` juge la présentation
   effective des cellules et les blocs internes sur leur fond hérité,
   y compris le texte du thème sur fond explicite de cellule/colonne
   (paire `cell_background`, correction suggérée sans patch
   automatique). La mesure historique de parité (26,1 mm) est
   conservée au niveau page. Grille de tableau validée exactement
   (rowspan couvrant compté, rowspan d'en-tête et dépassement des
   lignes refusés, colspan/rowspan 1–64).
8. **Chemins historiques conservés** : liste sans champ M4.6 =
   marqueurs Typst `-`/`+` et définitions DOCX partagées d'avant ;
   tableau sans champ pro = génération d'avant. Zéro régression
   géométrique sur les documents M1-M4.5, démos rejouées.

## M4.5 — Typographie fine (2026-12-20)

Périmètre : section M4.5 de l'audit de couverture
(`../../COUVERTURE-60.md`) — alignement justifié/gauche/centre/droite,
interligne, espaces avant/après, retraits (première ligne, gauche,
droite, suspendu, négatif), tabulations et taquets, souligné, barré,
surlignage, petites capitales, couleur/taille/police par run.

1. **Champs plats sur le paragraphe**, pas d'objet `format` imbriqué :
   `align`, `line_spacing`, `space_before_pt`, `space_after_pt`,
   `indent_left_mm`, `indent_right_mm`, `first_line_indent_mm`,
   `hanging_indent_mm`, `tab_stops`. Cohérent avec les champs existants
   (`widow_orphan_control`, `keep_together`) et adressable par
   `update_block`. Deux opérations dédiées s'ajoutent pour l'agent :
   `set_paragraph_format` et `set_run_format` (fusion de champs,
   `null`/`false` retire le champ, forme canonique).
2. **Défaut d'alignement : justifié**, comme le rendu historique
   (`par(justify: true)`) et le DOCX historique (`jc both`). `align`
   absent ou `"justify"` génère exactement le code d'avant M4.5 :
   aucune régression géométrique sur les documents existants.
3. **Interligne = multiple façon Word** (`line_spacing: 1.5`), pas de
   valeur exacte en points. DOCX : `w:line = multiple × 240`,
   `lineRule auto`. Typst : `leading = (1,2 × multiple − 1) em`,
   l'interligne simple valant ≈ 1,2 em de ligne de base. C'est une
   approximation documentée : la hauteur de ligne exacte dépend de la
   police dans les deux moteurs.
4. **Espaces avant/après en points, sémantique Word** (distance entre
   hauteurs de ligne). Typst mesure `above`/`below` entre boîtes de
   ligne (~0,66 em) : le backend ajoute une compensation
   `(leading + 1 − 0,66) × body_pt`, mesurée sur le rendu, pour que
   `space_after_pt: 0` ne colle pas les lignes de base et que 36 pt
   valent 36 pt au-delà de la hauteur de ligne. Limite : deux espaces
   adjacents (après + avant) se fusionnent au maximum côté Typst,
   alors que Word les additionne.
5. **Retrait de première ligne en `#h()` initial**, pas
   `par(first-line-indent)` : vérifié sur Typst 0.15.1, le paramètre
   natif ne s'applique pas dans un `#block` isolé, même avec
   `all: true`. Le retrait suspendu utilise en revanche le natif
   `par(hanging-indent)`, qui fonctionne. Retraits gauche/droite en
   `#pad` (négatifs acceptés, bornés à −30 mm par la validation ;
   l'audit signale tout dépassement de page réel).
6. **Tabulations calculées par mesure** : Typst n'a pas de taquets
   natifs. Le paragraphe à `\t` est généré en `#context` : chaque
   segment est mesuré (`measure`), le saut vise le prochain taquet
   au-delà de la position courante (convention Word), avec alignement
   `left`/`center`/`right`/`decimal` du segment suivant et points de
   conduite en `repeat`. Positions en mm depuis le bord gauche de la
   zone de texte, retraits compris dans la position initiale. Sans
   taquet (ou au-delà du dernier) : prochain multiple de 12,7 mm,
   comme le `defaultTabStop` Word. Limite assumée : conçu pour les
   lignes courtes (libellé/valeur) ; si un segment se replie sur
   plusieurs lignes, la mesure non repliée clampe le saut à 0 et
   l'audit géométrique signale tout dépassement réel. Hors paragraphe
   (titre, liste, cellule, encadré), `\t` vaut un saut fixe de
   12,7 mm en PDF et un `<w:tab/>` par défaut en DOCX.
7. **Surlignage couleur libre en ombrage** : DOCX `w:shd` (pas
   `w:highlight`, limité aux couleurs nommées de Word), Typst
   `#highlight(fill:)`. La couleur de run prime sur la couleur forcée
   (blanc d'en-tête de tableau) et sur le style Hyperlink ; la police
   explicite prime sur la mono du code, dont l'ombrage reste.
8. **Contraste de run jugé sur fond effectif** : `CONTRAST_TOO_LOW`
   couvre désormais tout run portant `color` ou `highlight`, contre
   son fond réel (surlignage, accent d'en-tête de tableau, surface
   d'encadré, sinon blanc), seuil WCAG AA 4,5:1 et 3:1 en grand
   texte (≥ 18 pt, ou ≥ 14 pt gras). Patch suggéré quand les runs
   sont adressables (paragraphe/titre/encadré). Les paires du thème
   restent jugées comme avant.
9. **Police de run absente = `FONT_MISSING` localisé au bloc**
   (`scope: "run"`, le thème porte `scope: "theme"`), patch de
   remplacement par le repli quand les runs sont adressables. Même
   famille absente que le thème : pas de doublon par bloc.
10. **Bornes de validation** : interligne 0,5–4 ; espaces 0–200 pt ;
    retraits −30–120 mm (première ligne/suspendu 0–60, exclusifs) ;
    taquets ≤ 16, positions 0–250 mm strictement croissantes ;
    taille de run 4–96 pt (DOCX arrondit au demi-point) ; couleurs
    `#rrggbb` uniquement. `sup` et `sub` exclusifs (le DOCX émettait
    deux `vertAlign` sinon).
