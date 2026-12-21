# Contribuer à pagette

Merci de contribuer. pagette a une règle qui prime sur toutes les autres :

**Rien de simulé.** Ce qui est annoncé est modélisé, rendu en PDF, exporté
en DOCX et testé — ou listé comme différé dans `docs/ETAT.md` et dit par
`pagette doctor`. Un diagnostic se mesure sur le rendu, jamais sur une
estimation du modèle quand la géométrie est disponible.

## Avant de coder

1. Lisez `SKILL.md` (le contrat côté agent), `docs/ETAT.md` (fait /
   différé / mesuré), `docs/DECISIONS.md` (arbitrages) et
   `docs/DIAGNOSTICS.md` (catalogue).
2. Pour une fonctionnalité : elle doit exister dans le schéma
   (`schema/pagette-0.1.schema.json`, source unique), la validation, le
   rendu PDF, l'export DOCX, les patches si elle est adressable, et les
   tests. Une fonctionnalité à moitié branchée fait baisser la couverture
   mesurée au lieu de la monter.
3. Pour un diagnostic : code au catalogue (`crates/core/src/audit.rs`),
   énumération du schéma synchronisée (un test verrouille
   schéma == catalogue), fixture défectueuse + corrigée dans
   `tests/fixtures/diagnostics/`, entrée régénérée dans
   `docs/DIAGNOSTICS.md` (`scripts/gen-diagnostics-doc.py`).

## Vérifications obligatoires

```bash
./scripts/ci.sh                # fmt --check, clippy -D warnings, tests, licences
./scripts/corpus.sh            # corpus doré score 100, PDF+DOCX, LibreOffice
./scripts/fuzz.sh              # entrées hostiles : aucun panic, erreurs structurées
./scripts/acceptance-skill.sh  # boucle SKILL.md, parité CLI/MCP/API
./scripts/demo.sh              # + demo-m2 … demo-m48 selon le périmètre touché
```

Tout doit être vert avant de proposer un changement. Les temps et tailles
annoncés dans la documentation sont des mesures datées sur machine
nommée, pas des estimations : si votre changement les déplace,
re-mesurez et mettez à jour `docs/ETAT.md`.

## Conventions

- Français pour la documentation, les messages de diagnostic et les
  commentaires ; identifiants de code en anglais quand l'écosystème
  l'impose, français accepté dans le domaine documentaire.
- Dépendances épinglées exactement quand leur API est instable (Typst,
  rmcp, axum, tokio) ; toute nouvelle dépendance passe l'audit licences
  (`scripts/audit-licences.py`, `deny.toml`) : permissif compatible
  Apache-2.0 seulement.
- Aucun réseau, aucun asset hors de l'espace de travail confiné, aucune
  police système : le rendu est déterministe.
- Erreurs structurées et localisées (chemin JSON ou identifiant de bloc),
  codes de sortie stables 0/2/3/4, jamais de panic sur entrée utilisateur
  (le fuzzing borné le vérifie).
- Les trois interfaces partagent le noyau : un changement de comportement
  vaut pour CLI, MCP et API, ou il est documenté comme spécifique.

## Signaler un bug

Joignez le document JSON minimal qui reproduit, la sortie de
`pagette audit` et de `pagette doctor`, et le comportement attendu.
Un bloc visible mais `BLOCK_NOT_MEASURED` est un bug moteur : signalez-le
avec le document.
