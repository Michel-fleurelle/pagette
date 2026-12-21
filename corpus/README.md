# Corpus doré pagette

Sept documents de démonstration — **données fictives, annoncées comme
telles dans chaque document** — qui couvrent les usages réels visés par
pagette. Tous auditent à **score 100, zéro diagnostic**, exportent en
PDF + DOCX vérifiés, et leurs DOCX s'ouvrent sous LibreOffice.
Régénération assertée : `scripts/corpus.sh` (rapport JSON dans
`dist/corpus/rapport-corpus.json`).

| Document | Usage démontré |
|---|---|
| `rapport.json` | Rapport de 5 pages : sommaire, tableau banded à légende numérotée, image, encadrés |
| `lettre.json` | Lettre formelle : expéditeur, objet, liste, formule de politesse |
| `cours.json` | Cours : plan, citation, liste à cocher, grille en tableau, deux colonnes |
| `devis-facture.json` | Modèle de publipostage : variables typées/calculées, champs, condition ; enregistrements `.json` et `.csv` (3 clients fictifs) |
| `memoire.json` | Mémoire : notes de bas de page/fin, légendes numérotées, tables des figures/tableaux, renvois croisés, bibliographie en retrait suspendu |
| `cv.json` | CV : tabulations datées, tableau de compétences minimal, listes |
| `affiche.json` | Affiche A5 simple : grands corps, image, thème personnalisé |

`assets/banniere.png` est l'image de démonstration partagée (1600×800,
générée pour le projet). Ces documents sont des modèles copiables :
remplacez le contenu, gardez les identifiants de blocs stables, auditez
jusqu'à score 100, exportez. Voir `SKILL.md` §3.
