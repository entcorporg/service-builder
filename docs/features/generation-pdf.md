# Génération de PDF

| | |
| --- | --- |
| Branche | `feature/generation-pdf` |
| Famille | Bloc de flux |
| État | Implémentée : huit blocs (`pdfDocument`, `pdfText`, `pdfColumns`, `pdfTable`, `pdfFields`, `pdfImage`, `pdfSeparator`, `pdfRender`), voir `docs/ARCHITECTURE.md`, « Documents PDF ». Restent les polices embarquées (PDF/A, autres alphabets) et la réponse d'une route en `application/pdf` |
| Référence open source | [Typst](https://github.com/typst/typst) |
| Licence | Apache-2.0 |
| Langage d'origine | Rust |
| Portage vers Rust | **Déjà en Rust** |

## La feature

Produire un PDF (facture, avoir, devis, attestation, bon de livraison) depuis les données du flux, puis le stocker ou le
renvoyer.

## Pourquoi c'est pertinent pour Service Builder

Complète les blocs objet (S3) et l'éditeur de modèles de mail.

## Ce qui est fait

Le document se construit **dans le flux**, bloc après bloc, plutôt que depuis un modèle écrit dans un langage à part :

- `pdfDocument` commence un document (format, marges, titre, pied de chaque page, numéros de page) ;
- `pdfText`, `pdfColumns`, `pdfTable`, `pdfFields`, `pdfImage` et `pdfSeparator` y ajoutent un paragraphe, deux textes
  côte à côte, un tableau alimenté par une liste (en-tête répété sur chaque page), des lignes libellé / valeur (les
  totaux), un logo, un espace, un trait ou un saut de page ;
- `pdfRender` donne le fichier en base64, pour `objectPut` ou la réponse.

Deux opérations écrivent les montants : `formatNumber(nombre, décimales, langue)` et `formatCents(centimes, langue)`.
Une condition ou une boucle du flux peut ajouter des blocs : une mention selon le pays du client, un tableau par lot.

## L'éditeur

La carte d'un `pdfDocument` ouvre une page d'édition, sur le modèle de l'éditeur de mails : la liste des blocs, les
pages du document telles qu'elles seront (mises en page par le module que le service exécute, avec des données
d'exemple que l'on remplace par les siennes), les réglages du bloc sélectionné, et un bouton qui écrit le vrai fichier
et l'ouvre. Voir `docs/ARCHITECTURE.md`, « Documents PDF ».

## Pourquoi pas Typst, pour l'instant

La première piste de cette fiche était un modèle `.typ` et une étape `RenderPdf`. Elle a été écartée pour une première
version : un modèle Typst est un langage de plus à écrire à la main, que l'éditeur ne type pas (un champ renommé ne se
verrait qu'à l'exécution), et le compilateur alourdit nettement la compilation de chaque service qui s'en sert. Les blocs
restent dans le modèle typé du projet (chemins vérifiés, renommages en cascade) et le module qui écrit le fichier n'a
que deux dépendances légères (`png`, `flate2`). Typst reste la bonne piste pour ce que les blocs ne font pas : une mise
en page libre, des polices embarquées, d'autres alphabets.

## Limites

- Police Helvetica, alphabet latin d'Europe de l'Ouest (Windows-1252) : tout autre caractère s'écrit `?`.
- Pas de PDF/A ni de Factur-X (voir la fiche *Facture électronique*).
- Une route ne répond pas encore les octets en `application/pdf` : le fichier voyage en base64, ou par une URL signée.

## Autres projets regardés

- Gotenberg — MIT, Go : HTML vers PDF par Chromium, un conteneur de plus.

## Vérification

Licence lue dans le fichier de licence du dépôt de référence le 2026-11-14 ; à relire avant de reprendre du code, les
licences changent. Les blocs ont été vérifiés le 2026-12-19 : tests du module, facture de 4 pages relue par poppler,
compilation du service généré de l'échantillon. Non vérifié : Acrobat, les navigateurs, l'impression.
