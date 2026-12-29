# Vehicle signal definitions

`signals.tsv` in this folder and `tests/data/obdb-recorded.tsv` are **not** under the program's
MIT or Apache licence. They are adapted from the [OBDb](https://github.com/OBDb), by OBDb
contributors, and licensed under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)
(full text in `LICENSE`).

- **Changes:** only the Audi models and only service 22 were taken. Equal definitions were
  merged, and everything was rewritten as a table. The source commits are named in the file.
- **If you change and share these files,** they must stay under the same licence, and the credit
  must stay. The program's own code is not affected.
- **To update them:** `python tools/import_obdb.py <download folder>`. It compares every signal
  with the answers of real cars that OBDb publishes, and prints what differs.
- **Corrections** are best sent to OBDb, so that everyone gets them. OBDb asks makers of
  programs that use its data to get in touch before a release: see
  [its page](https://github.com/OBDb#get-in-touch).
