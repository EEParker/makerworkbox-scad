# Other editors

`makerworkbox-scad lsp` is a language server. An editor starts it and gets errors, completion, documentation, go to definition, references, rename, an outline, folding and formatting for `.scad` files.

Build it with `cargo build --release`. The program is then `target\release\makerworkbox-scad.exe`. The settings below expect its folder on the `PATH`; otherwise write the whole path, with `/` or `\\`.

Open the folder of the project, not a single file. References and rename look at all `.scad` files in that folder. Files outside of it, such as libraries, are read but never changed. Libraries are found through `OPENSCADPATH` and in the library folder of OpenSCAD.

## VS Code

VS Code needs an extension to start a language server. This one has no other content. Make a folder with these two files:

`package.json`

```json
{
  "name": "makerworkbox-scad",
  "publisher": "local",
  "version": "0.1.0",
  "engines": { "vscode": "^1.91.0" },
  "main": "extension.js",
  "activationEvents": ["onLanguage:openscad"],
  "contributes": {
    "languages": [{ "id": "openscad", "aliases": ["OpenSCAD"], "extensions": [".scad"] }],
    "configuration": {
      "title": "makerworkbox-scad",
      "properties": { "makerworkbox-scad.program": { "type": "string", "default": "makerworkbox-scad", "description": "Path of makerworkbox-scad" } }
    }
  },
  "dependencies": { "vscode-languageclient": "^12.0.0" }
}
```

`extension.js`

```js
const { workspace } = require('vscode');
const { LanguageClient } = require('vscode-languageclient/node');

let client;

exports.activate = () => {
  const command = workspace.getConfiguration('makerworkbox-scad').get('program');
  const documentSelector = [{ language: 'openscad' }];
  client = new LanguageClient('makerworkbox-scad', { command, args: ['lsp'] }, { documentSelector });
  return client.start();
};
exports.deactivate = () => client?.stop();
```

Then, in that folder:

```powershell
npm install
npx @vscode/vsce package --allow-missing-repository --skip-license
code --install-extension makerworkbox-scad-0.1.0.vsix
```

If the program is not on the `PATH`, set `makerworkbox-scad.program` in the settings. Remove other OpenSCAD extensions that offer the same functions, or both answer. The extension does not colour the text; an extension with a grammar for OpenSCAD can do that.

To format on saving:

```json
"[openscad]": { "editor.formatOnSave": true }
```

## Neovim

Version 0.11 or later, in `init.lua`:

```lua
vim.filetype.add({ extension = { scad = 'openscad' } })
vim.lsp.config('makerworkbox_scad', {
  cmd = { 'makerworkbox-scad', 'lsp' },
  filetypes = { 'openscad' },
  root_markers = { '.git' },
})
vim.lsp.enable('makerworkbox_scad')
```

`grn` renames, `grr` lists references, `K` shows documentation, and `:lua vim.lsp.buf.format()` formats. Without a `.git` folder above the file, the server uses the files next to it.

## Helix

In `languages.toml` in the configuration folder, which is `%AppData%\helix` on Windows:

```toml
[language-server.makerworkbox-scad]
command = "makerworkbox-scad"
args = ["lsp"]

[[language]]
name = "openscad"
scope = "source.openscad"
file-types = ["scad"]
language-servers = ["makerworkbox-scad"]
indent = { tab-width = 4, unit = "    " }
auto-format = true
```

`hx --health openscad` shows whether the server is found. `Space r` renames, `g r` lists references, `Space k` shows documentation.

## Others

Start `makerworkbox-scad lsp` for the file type `openscad`. It uses standard input and output, positions in UTF-16, and the whole text for each change.
