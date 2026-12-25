# laravel-database-truncation: art concept

**Job:** empties the test database's tables between tests (or gives each test its own database), so
writes really commit, and never touches the `migrations` table.

**Metaphor:** a classroom board wiped between lessons. `users` and `posts` have been rubbed out with
the felt eraser (the header row, the schema, stays; the rows are ghosts in the chalk dust), `countries`
is kept with `except()`, and `migrations` is boxed off with the "DO NOT ERASE" every teacher writes.
The real call `truncate().await?;` is chalked underneath, and "ids restart at 1" is noted on the smear.

- **Concept family:** object (classroom board) + hand-drawn diagram.
- **Truth:** table and migration names are the crate's own test migration
  (`tests/migrations/2026_12_24_000000_create_users_and_posts.rs`); the API calls are from the README.
- **Type:** Familjen Grotesk 700 (label on the chalk tray), Kalam (chalk handwriting), Chivo Mono (real
  code only). All OFL, from Fontsource.
- **Palette:** Chalkboard (`#1E2B24` slate, `#F1F4EE` chalk, `#8FE3C9` mint) on an aluminium-grey frame;
  the light banner is the same board as a whiteboard with a teal (`#00838A`) marker. No brown, no wood.
- **Medium:** flat SVG + rough.js strokes, a noise mask for chalk grain, a displaced blur for the
  eraser smear. Rendered with `art/src/render.sh`.
- **Human touch:** the eraser smear only half covers the rows, the "DO NOT ERASE" is crooked and
  crammed against its box, the felt eraser and a chalk stub lie askew on the tray.
- **Icon:** a chalk table whose header row is filled in mint and whose rows are wiped.
