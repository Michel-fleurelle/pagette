# pagette

Moteur documentaire **headless** pour agents IA : un document JSON structuré,
un audit géométrique **mesuré sur le rendu**, des diagnostics actionnables,
des corrections sûres, et un export PDF/DOCX **bloqué tant qu'un défaut
critique subsiste**.

Un agent qui écrit un document ne voit pas la page. pagette la lui rend
mesurable : « le tableau `ventes` dépasse sa zone utile de 26,1 mm, page 2 »
plutôt qu'un PDF défectueux découvert à la lecture humaine. Un noyau, un
binaire, trois interfaces — **CLI** de référence, **MCP stdio** dès la v0.1,
**API HTTP** auto-hébergée — un seul schéma JSON versionné (`pagette/0.1`),
des diagnostics strictement identiques partout.

Licence **Apache-2.0**. État : **v0.1.0 préparée** (M0–M5 local : noyau et
parité CLI, catalogue de 18 diagnostics, DOCX natif vérifié sous
LibreOffice, MCP + API, typographie fine, listes et tableaux pro,
références, champs et publipostage, corpus doré, fuzzing borné, release
locale empaquetée). Agent ? Commencez par [SKILL.md](SKILL.md) : c'est le
mode d'emploi complet, recette du rapport de 5 pages incluse.

## La boucle en 60 secondes

```bash
pagette audit examples/rapport-defectueux.json
# → TABLE_OVERFLOW_X, bloc « ventes », page 2, débordement mesuré 26,1 mm, score 75, exit 2
pagette export examples/rapport-defectueux.json --out dist
# → refusé : diagnostics bloquants, exit 2
pagette fix examples/rapport-defectueux.json --safe --out rapport-corrige.json
# → colonnes 80/55/65 → 69,6/47,9/56,5 mm, re-audit score 100
pagette export rapport-corrige.json --to pdf,docx --out dist
# → PDF propre + DOCX éditable
```

Score qualité : `100 − 25×erreurs − 5×avertissements`. L'export est gardé
par les erreurs (`--force` pour déroger, en connaissance de cause).
Sortie JSON stable, codes de sortie `0` ok, `2` diagnostics bloquants,
`3` entrée invalide, `4` erreur moteur.

## Installation

En attendant les binaires de la première release publique, build depuis
les sources (Rust stable, aucune dépendance système, polices embarquées) :

```bash
git clone <dépôt pagette> && cd pagette
cargo build --release --locked
./target/release/pagette doctor   # version, schéma, polices, limites
./target/release/pagette schema --summary
```

L'archive de distribution (binaire + `SKILL.md` + corpus + exemples +
SBOM + empreintes SHA-256) est produite par `scripts/release-local.sh`
en local et, après publication du dépôt, par le workflow GitHub Actions
de release sur tag `v*` (Linux, macOS Intel/Apple Silicon, Windows).

## Ce que pagette sait faire

- **Modèle sémantique** : sections avec en-tête/pied et colonnes, thèmes à
  jetons (rapport, lettre, cours + personnalisés), titres 1–4, runs riches
  (gras, italique, souligné, barré, petites capitales, code, exposant,
  liens, couleur, surlignage, taille, police), alignements dont justifié,
  interligne, espaces, retraits, tabulations à taquets, listes imbriquées
  numérotées (formats, départ, reprise, multi-niveaux, à cocher),
  tableaux pro (styles, bordures/fonds, alignement vertical, contenu riche
  en cellule, en-tête répété, ligne de total), images avec alt obligatoire,
  encadrés, sommaire automatique.
- **Références** : notes de bas de page et de fin, légendes numérotées
  (Figure/Tableau, étiquettes personnalisées), tables des figures et des
  tableaux, renvois croisés résolus au rendu.
- **Champs et publipostage** : variables typées et calculées `{{nom}}`
  (texte, nombre, entier, booléen, date, heure, monnaie ; défaut, format,
  locale, contraintes, expressions), champs page/date/titre/variable/
  merge_field/if natifs en DOCX, conditions de bloc, fusion JSON/CSV
  **gardée par enregistrement** (un défectueux est bloqué et rapporté,
  les autres passent).
- **Audit géométrique** : 18 diagnostics mesurés sur le rendu Typst
  (débordements, pagination, contraste WCAG, polices/glyphes, sommaire
  périmé, liens, variables non résolues…), chacun localisé par bloc, page
  et millimètres, avec correction sûre automatique quand elle existe.
  Catalogue : `pagette diagnostics` ou [docs/DIAGNOSTICS.md](docs/DIAGNOSTICS.md).
- **Patches transactionnels** : 23 opérations adressées par identifiant de
  bloc, `dry-run`, rejet en mode strict si le score se dégrade.
- **DOCX éditable** en OOXML direct : styles, listes numérotées réelles,
  tableaux réels, champs PAGE/NUMPAGES/TOC/SEQ/REF, notes natives,
  en-têtes/pieds, images avec alt. Pas un PDF déguisé.

## Exemples copiables

### CLI

```bash
pagette init rapport.json --theme rapport --title "Rapport trimestriel"
pagette validate rapport.json
pagette audit rapport.json
pagette fix rapport.json --safe --out rapport-corrige.json
pagette export rapport-corrige.json --to pdf,docx --out dist
pagette preview rapport-corrige.json --pages 1-3 --out dist
pagette merge corpus/devis-facture.json corpus/devis-facture-enregistrements.csv \
  --mode combined --to pdf,docx,json --out dist/fusion
```

Commandes : `init`, `validate`, `audit`, `fix`, `apply`, `export`,
`merge`, `preview`, `inspect`, `schema`, `diagnostics`, `doctor`,
`mcp`, `serve`. `pagette --help` donne la syntaxe exacte.

### MCP (agents)

```json
{
  "mcpServers": {
    "pagette": {
      "command": "/chemin/vers/pagette",
      "args": ["mcp", "--root", "/chemin/vers/mon-espace-de-travail"]
    }
  }
}
```

12 outils `document_*` / `pagette_*`, ressources `pagette://schema`,
`pagette://diagnostics`, `pagette://themes`, `pagette://examples/…`.
Documents inline ou chemins relatifs confinés à la racine ; payloads
identiques au CLI. Stdio seulement en v0.1.

### API HTTP (auto-hébergée)

```bash
PAGETTE_API_TOKEN='un-jeton-long-et-secret' pagette serve --root /chemin/espace
curl -s localhost:8787/v1/health
curl -s -H "Authorization: Bearer $PAGETTE_API_TOKEN" \
     -H "Content-Type: application/json" \
     -d '{"document": {…}}' localhost:8787/v1/audit
# → mêmes diagnostics que CLI/MCP ; 422 si bloquants, 401 sans jeton,
#   413 corps trop gros, 429 concurrence pleine, 504 timeout
curl -s -H "Authorization: Bearer $PAGETTE_API_TOKEN" \
     -H "Content-Type: application/json" \
     -d '{"document": {…}, "to": ["pdf", "docx"]}' localhost:8787/v1/export
# → fichiers en base64 dans la réponse, aucun écrit serveur
```

Écoute localhost par défaut ; jeton obligatoire hors localhost. TLS non
inclus : reverse proxy attendu.

## Corpus doré et preuves

`corpus/` contient sept documents réels de démonstration (données
fictives annoncées) : rapport de 5 pages, lettre, cours, devis/facture en
publipostage, mémoire avec notes et renvois, CV, affiche simple — tous
audités à **score 100**, exports PDF+DOCX vérifiés et DOCX ouverts sous
LibreOffice par `scripts/corpus.sh` (régénération assertée).

```bash
./scripts/ci.sh               # fmt, clippy -D warnings, tests, licences
./scripts/corpus.sh           # corpus doré : score 100, PDF+DOCX, LibreOffice
./scripts/fuzz.sh             # fuzzing borné, graine fixe, aucun panic
./scripts/acceptance-skill.sh # acceptation SKILL.md (rapport 5 pages, parité CLI/MCP/API)
./scripts/release-local.sh    # build + SBOM + archive + SHA-256, en local
./scripts/demo.sh             # … et demo-m2 … demo-m48 : chaque jalon rejoué
```

## Couverture mesurée : 64,5 % pondéré

pagette vise à terme 90 % des usages documentaires réels. La couverture
actuelle est **mesurée, pas déclarée** : 91 fonctionnalités
Word/LibreOffice en 14 familles, notées 0/0,25/0,5/0,75/1 selon des
preuves vérifiées dans le schéma, le code et les tests (ce qui n'est pas
testé ou pas exporté dans les deux formats ne compte pas plein), pondérées
par l'usage réel (1–5, jugement explicité : il n'existe pas de corpus
public de fréquence des fonctions Word).

| Mesure | Résultat |
|---|---:|
| Couverture pondérée par l'usage | **64,5 %** (209,00 / 324) |
| Couverture non pondérée | 58,5 % (53,25 / 91) |
| Sensibilité (variantes de pondération) | 61,7 % à 69,2 % en pondéré |
| Seuil de publication posé par le mainteneur | 60 % — franchi |

Les familles faibles sont nommées : formulaires (0 %), révision/suivi de
modifications (~8 %), import/export (~49 %). La méthode complète, le
détail par famille et les sensibilités sont dans l'audit de couverture du
projet ; [docs/ETAT.md](docs/ETAT.md) dit ce qui est fait, différé et
mesuré, [docs/DECISIONS.md](docs/DECISIONS.md) les arbitrages.

## Limites honnêtes

- **Word réel non vérifié** : le DOCX est vérifié sous LibreOffice
  (ouverture, conversion, pagination proche) ; Microsoft Word (champ TOC
  régénéré, colonnes, PAGEREF) reste à confirmer sur Office.
- La pagination DOCX est recalculée par Word/LibreOffice avec ses
  polices ; l'audit géométrique est celui du rendu PDF. Numéros de
  sommaire DOCX pré-remplis = pages du rendu jusqu'à régénération.
- Polices embarquées seulement (Libertinus Serif, New Computer Modern,
  DejaVu Sans Mono) : toute autre famille est signalée `FONT_MISSING`,
  jamais substituée en silence.
- Pas de formulaires, pas de suivi de modifications, pas de bibliographie
  automatique, pas d'import DOCX fidèle en v0.1 (voir couverture).
- MCP Streamable HTTP différé (stdio seulement) ; TLS API à fournir par
  reverse proxy ; assets par chemin confiné, pas en base64.
- Détails : interligne multiple seulement, souligné/barré simples,
  tabulations pour lignes courtes, cases à cocher en symbole, notes sans
  redémarrage de numérotation, dates/heures UTC sans base de fuseaux.
  Détail complet dans [docs/ETAT.md](docs/ETAT.md) et [SKILL.md](SKILL.md) §10.

## Architecture

Workspace Cargo, un noyau, des adaptateurs minces. Backend de mise en
page Typst 0.15.1 épinglé exactement, isolé et remplaçable ; géométrie par
plages Span du source généré.

```text
crates/core           modèle, validation, patches, diagnostics, champs/variables, score
crates/backend-typst  génération Typst, World confiné, géométrie par Span, PDF/PNG
crates/export-docx    DOCX éditable (OOXML direct)
crates/service        opérations partagées (audit, fix, patch, export, publipostage)
crates/cli            contrat CLI JSON
crates/mcp            adaptateur MCP stdio (rmcp officiel)
crates/api            adaptateur API HTTP (axum, auth, limites)
crates/bin            binaire unique pagette
schema/               schéma JSON versionné, source unique
corpus/               corpus doré (7 documents score 100)
examples/             dont le document volontairement défectueux
```

## Contribuer

Voir [CONTRIBUTING.md](CONTRIBUTING.md). En résumé : rien de simulé —
toute fonctionnalité annoncée est modélisée, rendue, exportée et testée,
ou listée comme différée ; les diagnostics se mesurent sur le rendu ; la
CI locale (`scripts/ci.sh`) et les preuves M5 doivent rester vertes.

## Licence

Apache-2.0 — voir [LICENSE](LICENSE). Les dépendances du lockfile sont
toutes sous licences permissives compatibles (audit reproductible :
`scripts/audit-licences.py`, SBOM CycloneDX dans l'archive de
distribution).
