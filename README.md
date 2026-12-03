# crownos-file-index

The search index of the home folder for CrownOS, like Spotlight's: file names,
the text of documents and code, and the meaning of that text.

- `crownos-file-indexd` keeps the index current. It crawls the home folder
  once at start, then follows only real changes (made, written, renamed,
  removed) through inotify. It runs at idle priority and limits itself to a
  share of one core.
- Names and text go into SQLite FTS5. Text is read only from text files
  (an allow-list of extensions, at most 1 MiB) and from PDFs (the first 30
  pages, through Poppler's `pdftotext`). Binary files are found by name only.
- Search by meaning reads the start of each text file with the
  `bge-small-en-v1.5` model on the CPU (through `candle`) and keeps a vector
  for each passage. The daemon answers searches by meaning over the
  `crownos-file-index` crownos-ipc service, so only one process loads the
  model. Without the model, the daemon indexes names and text only.

## Crates

| Crate | What it does |
|---|---|
| `crates/file-index` | The index: crawl, text extraction, SQLite storage, search, passage vectors, IPC contract |
| `crates/embed` | Text to vectors with `bge-small-en-v1.5` on the CPU |
| `crates/indexd` | The `crownos-file-indexd` daemon |

## Build

Clone it beside `crownos-ipc` and `crownos-config`, as in the CrownOS
workspace, then:

```sh
cargo build --release
```

## Run

```sh
install -Dm755 target/release/crownos-file-indexd /usr/bin/crownos-file-indexd
install -Dm644 packaging/systemd/crownos-file-indexd.service ~/.config/systemd/user/
systemctl --user enable --now crownos-file-indexd
```

The index is at `~/.local/share/crownos/file-index.sqlite`. For search by
meaning, put `config.json`, `tokenizer.json` and `model.safetensors` from
[BAAI/bge-small-en-v1.5](https://huggingface.co/BAAI/bge-small-en-v1.5) in
`~/.local/share/crownos/models/bge-small-en-v1.5/`.

Folders to find by name and text but not by meaning go in
`~/.config/crownos/file_index.ron`:

```ron
(meaning_skips: ["src/linux"])
```

The service file pins the daemon to CPUs 1-6, the efficiency cores of an
Apple M5. Change `CPUAffinity` for another CPU.

## License

MIT OR Apache-2.0.
