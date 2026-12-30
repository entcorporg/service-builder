# Lecture d'un classeur Excel

| | |
| --- | --- |
| Branche | `feature/lecture-xlsx` |
| Famille | Bloc de flux |
| État | Implémentée : le bloc `xlsxRead`, voir `docs/ARCHITECTURE.md`, « Classeurs Excel ». Lecture seule ; restent l'écriture d'un `.xlsx` et la découpe d'une case qui porte plusieurs valeurs |
| Référence open source | [calamine](https://github.com/tafia/calamine) |
| Licence | MIT |
| Langage d'origine | Rust |
| Portage vers Rust | **Déjà en Rust** |

## La feature

Lire une feuille d'un `.xlsx` envoyé par un client et en faire une liste d'éléments typés, que le flux traite ensuite
comme n'importe quelle liste.

## Pourquoi c'est pertinent pour Service Builder

Une route lit déjà un CSV (`bodyFormat: "csv"`), mais ce que les gens tiennent à la main est le plus souvent un
classeur, et rarement une liste plate : un planning, un tarif ou un inventaire est un **tableau croisé**, avec des
libellés à gauche, des en-têtes en haut et une valeur là où ils se croisent.

## Ce qui est fait

Un bloc, `xlsxRead`, qui reste générique : il ouvre le fichier et rend une liste propre, sans rien savoir de ce que
les cases veulent dire.

| Le bloc | Le flux qui le suit |
| --- | --- |
| Ouvrir le fichier, refuser ce qui n'est pas un `.xlsx` | Reconnaître ce que les textes désignent |
| Limiter la taille, la taille décompressée et le nombre de cases | Signaler ce qu'il ne reconnaît pas |
| Lire les cases, les fusions et les dates | Comparer avec ce qu'il a déjà |
| Rendre une liste à plat, avec la case d'origine | Enregistrer |

Deux lectures : `table` (une ligne d'en-tête, un élément par ligne, comme le CSV) et `crosstab` (un élément par case
remplie). Pour ce tableau, avec deux lignes d'en-tête et une colonne de libellés :

|   | A | B | C | D |
|---|---|---|---|---|
| **1** | Poste | lundi 4 janvier | *(fusionnée avec B1)* | mardi 5 janvier |
| **2** |  | 5H25-13H30 | 13H25-21H30 | 5H25-13H30 |
| **3** | C - Opérateur | DUPONT JEAN | MARTIN LEA | DUPONT JEAN |

le bloc rend trois éléments :

| `cell` | `post` | `day` | `hours` | `name` |
|---|---|---|---|---|
| B3 | C - Opérateur | 2027-01-04 | 5H25-13H30 | DUPONT JEAN |
| C3 | C - Opérateur | 2027-01-04 | 13H25-21H30 | MARTIN LEA |
| D3 | C - Opérateur | 2027-01-05 | 5H25-13H30 | DUPONT JEAN |

Les noms des champs sont ceux du schéma choisi ; l'étape dit quel libellé, quel en-tête ou quelle case remplit chacun.

## Les pièges, et ce que le bloc en fait

- **Cases fusionnées** : seule la première porte une valeur dans le fichier. Elle est recopiée sur les en-têtes et les
  libellés couverts, sans jamais parcourir la région (elle peut couvrir toute la feuille).
- **Dates et heures** : ce sont des nombres (le 4 janvier 2027 vaut 46391, 5 h 25 vaut 0,2257). Rendues `2027-01-04`
  et `05:25`, sans fuseau, arrondies à la seconde.
- **Une case oubliée tout en bas de la feuille** étend la grille à dix-sept milliards de cases : les cases sont lues
  une par une (`worksheet_cells_reader`), jamais en grille.
- **Formules** : le fichier garde le dernier résultat calculé, qui est lu. S'il n'y en a pas, la case est refusée,
  pas passée sous silence.
- **Archive piégée** : la taille décompressée est comptée sur les octets lus, la taille annoncée n'est pas crue.

## Limites

- Lecture seule : rien n'écrit un `.xlsx`.
- `.xlsx` seulement : ni `.xls`, ni `.xlsm`, ni `.xlsb`, ni `.ods`.
- Plusieurs valeurs dans une case (séparées par un retour à la ligne) font un seul élément : c'est au flux de les
  séparer.
- Les couleurs et les styles ne sont pas lus (seul le format de nombre l'est, pour reconnaître une date).
- Une date n'a pas de fuseau : elle est lue comme un texte, que le flux convertit.

## Autres projets regardés

- `umya-spreadsheet` — MIT, Rust : lit et écrit, mais charge tout le classeur en mémoire.
- `rust_xlsxwriter` — MIT ou Apache-2.0, Rust : écriture seulement ; la piste pour un futur export.
