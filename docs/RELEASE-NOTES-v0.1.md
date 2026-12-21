# pagette v0.1.0 — notes de release

Première release de **pagette**, moteur documentaire headless pour agents
IA : document JSON structuré (`pagette/0.1`), audit géométrique mesuré sur
le rendu, diagnostics actionnables, corrections sûres, export PDF/DOCX
bloqué tant qu'un défaut critique subsiste. Un binaire, trois interfaces
(CLI, MCP stdio, API HTTP auto-hébergée), diagnostics identiques partout.
Licence Apache-2.0.

## Points forts

- **18 diagnostics mesurés** sur le rendu (débordements en mm, pagination,
  contraste WCAG, polices/glyphes, sommaire périmé, liens, variables non
  résolues…), localisés par bloc et page, corrections sûres automatiques
  (`pagette fix --safe`, re-audit obligatoire), score qualité 0–100.
- **Modèle riche** : sections, thèmes à jetons, typographie fine
  (justifié, interligne, retraits, tabulations, runs), listes et tableaux
  pro, notes de bas de page/fin, légendes numérotées, tables des
  figures/tableaux, renvois croisés, sommaire automatique.
- **Publipostage gardé** : variables typées et calculées `{{nom}}`, champs
  natifs DOCX (page, date, titre, variable, merge_field, if), fusion
  JSON/CSV avec garde par enregistrement.
- **DOCX éditable** en OOXML direct (styles, listes réelles, tableaux
  réels, champs TOC/PAGE/SEQ/REF, notes natives), vérifié sous
  LibreOffice. **Word réel non encore vérifié** : c'est la limite connue
  principale de cette v0.1, annoncée plutôt que cachée.
- **SKILL.md** complet pour les agents, corpus doré de 7 documents à
  score 100 (rapport 5 pages, lettre, cours, devis/facture, mémoire, CV,
  affiche), exemples dont un rapport volontairement défectueux
  (débordement mesuré de 26,1 mm, réparé par `fix --safe`).

## Couverture et mesures

- Couverture mesurée des usages documentaires réels : **64,5 % pondéré**
  (91 fonctionnalités, méthode et sensibilité dans le README ; seuil de
  publication de 60 % franchi). Formulaires, révision et import fidèle
  restent hors v0.1.
- Binaire Linux x86_64 : 56,0 Mio ; démarrage, audit et export
  mesurés dans `docs/ETAT.md` (machine partagée, médianes datées).
- 89 tests Cargo, CI verte (fmt, clippy `-D warnings`), démos
  M1–M4.8 rejouées, corpus doré asserté, fuzzing borné
  (421 cas, graine fixe, aucun panic), acceptation SKILL.md
  (rapport 5 pages, parité CLI/MCP/API) verte.
- Dépendances : 367 paquets du lockfile, licences permissives compatibles
  Apache-2.0 uniquement ; SBOM CycloneDX joint à la release.

## Installation

Téléchargez l'archive de votre OS (Linux x86_64, macOS Intel/Apple
Silicon, Windows x86_64), vérifiez l'empreinte dans `SHA256SUMS`, puis :

```bash
./pagette doctor
./pagette audit examples/rapport-defectueux.json
./pagette fix examples/rapport-defectueux.json --safe --out rapport-corrige.json
./pagette export rapport-corrige.json --to pdf,docx --out dist
```

Agents MCP : voir la configuration copiable dans le README et `SKILL.md`.

## Limites connues de la v0.1

Word réel non vérifié (LibreOffice vérifié) ; pagination DOCX recalculée
par le lecteur ; polices embarquées seulement ; MCP stdio seulement ;
TLS API par reverse proxy ; pas de formulaires, suivi de modifications,
bibliographie automatique ni import DOCX fidèle. Détail honnête :
`docs/ETAT.md` et `SKILL.md` §10.
