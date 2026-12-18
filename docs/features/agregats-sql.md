# Agrégats et auto-jointures dans le bloc SQL

| | |
| --- | --- |
| Branche | `feature/agregats-sql` |
| Famille | Bloc SQL |
| État | Implémentée en partie : agrégats, `GROUP BY`, champs calculés, sous-objets et sous-listes. Restent `HAVING` et l'auto-jointure |
| Référence open source | [PostgREST (fonctions d'agrégat)](https://github.com/PostgREST/postgrest) |
| Licence | MIT |
| Langage d'origine | Haskell |
| Portage vers Rust | **Réécriture à prévoir** |

## La feature

`GROUP BY`, `COUNT`, `SUM`, `AVG`, `MIN`, `MAX`, `HAVING`, et la jointure d'une table à elle-même, dans le bloc SQL typé.

## Pourquoi c'est pertinent pour Service Builder

Limite écrite noir sur blanc dans `docs/ARCHITECTURE.md` : « un agrégat ou une jointure d'une table à elle-même » s'écrit aujourd'hui en *Code Rust*. Tout tableau de bord, total ou statistique y passe.

## Ce qui est fait

Dans le bloc SQL typé (détail et codes dans `docs/ARCHITECTURE.md`, « Réponses imbriquées et agrégées ») :

- `op: aggregate` : `count`, `sum`, `min`, `max`, `avg` avec filtre, globaux ou par groupe (`groupBy`), en liste ou en dictionnaire, y compris par jour, semaine ou mois d'un fuseau ;
- agrégats par ligne d'une lecture (`aggregates`) sur une table enfant, champs calculés (`computed`), sous-objets (`columnAs` avec un chemin) et sous-listes (`children`, une requête pour toute la page) ;
- les règles `tenantColumn` et `softDelete` de chaque table lue s'appliquent partout.

Exemple : `sb sample showcase`, routes `GET /tenant/purchase-orders` et `GET /tenant/purchase-orders/{id}` ; vérification sur PostgreSQL : `scripts/verify-nested-reads.sh`.

## Ce qui reste

`HAVING`, la jointure d'une table à elle-même (alias de table), `count(distinct)`, une limite par parent dans une sous-liste.

## Portage vers Rust

Rien à porter du Haskell : c'est une extension du générateur SQL et du typage (le type d'un `SUM` dépend de la colonne, une colonne non groupée est refusée à l'édition).

## Intégration envisagée

Section « regrouper par » et colonnes calculées dans l'éditeur du bloc SQL ; alias de table pour l'auto-jointure.

## Autres projets regardés

- Hasura graphql-engine — Apache-2.0 : agrégats exposés par relation.
- SeaQuery — MIT / Apache-2.0, Rust : constructeur de requêtes, utile comme modèle de l'arbre SQL.

## Vérification

Licence lue dans le fichier de licence du dépôt de référence le 2026-11-14 ; à relire avant de reprendre du code, les licences changent. L'intégration envisagée est une première piste, pas une conception.
