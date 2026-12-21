# Publier pagette — le geste exact restant

État au 2026-12-20 : **tout est préparé en local, rien n'est publié.**
Aucun dépôt GitHub n'existe, aucun compte n'a été créé, aucun push n'a
eu lieu. La publication est le geste final du mainteneur, avec son compte.
Ce document dit les étapes précises, dans l'ordre, et ce qui doit être
vérifié avant d'annoncer.

## Ce qui est déjà prêt (prouvé en local, M5)

- Code M0–M4.8 + correction schéma `VARIABLE_UNRESOLVED` verrouillée par
  test (schéma == catalogue de 18 codes), 89 tests, CI locale verte.
- `SKILL.md`, README public, `CONTRIBUTING.md`, notes de release v0.1
  (`docs/RELEASE-NOTES-v0.1.md`), corpus doré score 100, fuzzing borné
  sans panic, acceptation SKILL.md verte (Word réel excepté, annoncé).
- Archive de distribution locale + SHA-256 + SBOM CycloneDX
  (`scripts/release-local.sh`, `dist/release/`).
- Workflows GitHub Actions prêts et cohérents avec les scripts locaux :
  `.github/workflows/ci.yml` (tests + preuves) et
  `.github/workflows/release.yml` (tag `v*` → binaires Linux/macOS
  Intel+Apple Silicon/Windows, empreintes, release GitHub avec les notes
  préparées). Inactifs tant qu'il n'y a pas de dépôt.
- Couverture mesurée 64,5 % pondéré, seuil de 60 % posé par le mainteneur franchi.

## Étape 0 — vérifications avant publication (à faire, non faites)

Ces vérifications n'ont **pas** été faites par API officielle à ce jour ;
ne pas les présenter comme acquises :

1. **Nom « pagette »** : disponibilité sur GitHub (nom de dépôt et
   d'organisation/utilisateur visé), crates.io, npm, PyPI — et recherche
   de marque (INPI/EUIPO au minimum) pour un moteur documentaire.
   Un homonyme gênant se découvre maintenant, pas après l'annonce.
2. **Licence** : Apache-2.0 est appliquée partout (LICENSE, Cargo.toml,
   SBOM) ; confirmer que c'est bien le choix final du mainteneur.
3. **Contenu du dépôt** : relire ce qui partira (pas de secrets, pas de
   chemins personnels, `dist/` et `target/` exclus par `.gitignore`,
   exemples et corpus aux données fictives annoncées comme telles).
4. **Word réel** si un Office est accessible avant l'annonce : ouvrir le
   DOCX du corpus rapport, régénérer le champ TOC, vérifier colonnes et
   pagination. Sinon, l'annonce dit « vérifié sous LibreOffice, Word à
   confirmer » — comme le README et les notes de release le disent déjà.

## Étapes de publication (compte du mainteneur requis)

1. **Créer le dépôt** sur GitHub avec le compte du mainteneur : nom `pagette`
   (sous réserve de l'étape 0), public, **sans** README/licence/.gitignore
   générés par GitHub (ils existent déjà dans le projet), description
   courte reprise du README.
2. **Initialiser et pousser** depuis le dossier local du projet :
   ```bash
   cd pagette
   git init -b main
   git add -A
   git status            # relire la liste : aucun secret, aucun dist/
   git commit -m "pagette v0.1.0 — moteur documentaire headless pour agents"
   git remote add origin https://github.com/<compte>/pagette.git
   git push -u origin main
   ```
   (Authentification GitHub du mainteneur : HTTPS avec jeton personnel ou SSH,
   selon son habitude ; aucun secret ne transite par l'agent.)
3. **Vérifier la CI** sur GitHub : les deux jobs (`test`, `preuves`)
   doivent passer au vert sur le premier push. Si un job échoue (par
   exemple installation LibreOffice ou toolchain), corriger et repousser
   **avant** de taguer.
4. **Taguer et pousser le tag** — c'est lui qui déclenche la release
   multi-OS :
   ```bash
   git tag -a v0.1.0 -m "pagette v0.1.0"
   git push origin v0.1.0
   ```
   Le workflow refuse un tag qui ne correspond pas à la version du
   `Cargo.toml` (0.1.0) : c'est voulu.
5. **Vérifier les binaires de la release CI** avant toute annonce :
   - la release GitHub `v0.1.0` contient 4 archives
     (Linux x86_64, macOS aarch64, macOS x86_64, Windows x86_64),
     `SHA256SUMS` et `sbom.cdx.json` ;
   - télécharger au moins l'archive Linux, vérifier `sha256sum -c`,
     lancer `./pagette doctor` et la boucle du README
     (audit défectueux → fix → export) depuis l'archive décompressée ;
   - si un OS échoue, ne pas annoncer : corriger, supprimer le tag et la
     release fautive, re-taguer (ou passer en v0.1.1 si la release a été
     vue publiquement).
6. **Annoncer** seulement après l'étape 5 : lien du dépôt, boucle en
   60 secondes, couverture mesurée 64,5 % avec sa méthode, limites
   honnêtes (Word réel non vérifié en tête). Pas de promesse au-delà de
   ce que `docs/ETAT.md` prouve.

## Risques et points de vigilance

- **Nom** : homonyme sur un registre ou marque existante (étape 0). Le
  renommage après annonce coûte plus cher qu'avant.
- **Premier contact** : la CI GitHub n'a jamais tourné (préparée, pas
  exécutée) ; prévoir un aller-retour de correction avant le tag.
- **Binaires non signés** : macOS Gatekeeper et Windows SmartScreen
  avertiront les premiers utilisateurs ; l'annonce peut le dire
  franchement. La signature/notarisation est un chantier séparé
  (comptes développeur payants), pas un prérequis v0.1 assumé.
- **Support** : un dépôt public attire des issues ; décider avant
  l'annonce du rythme de réponse tenable, et l'écrire dans le README si
  besoin. Ne pas promettre de SLA.
- **Sécurité** : `PAGETTE_API_TOKEN` et les jetons GitHub ne se partagent
  jamais en clair ; l'API `serve` hors localhost exige le jeton et un
  reverse proxy TLS, c'est documenté.
- **Réversibilité** : tant que le tag n'est pas poussé, tout est
  réversible en silence. Après annonce, on corrige par v0.1.1, on
  n'efface pas l'historique.

## Ce qui n'est pas à faire

- Ne pas publier sur crates.io/npm/PyPI dans le même geste sans décision
  explicite : la v0.1 se distribue en binaires GitHub + sources.
- Ne pas annoncer « compatible Word » tant que Word réel n'a pas ouvert
  un DOCX pagette.
- Ne pas présenter la couverture de 64,5 % sans sa méthode : c'est un
  jugement pondéré explicité, pas une statistique.
