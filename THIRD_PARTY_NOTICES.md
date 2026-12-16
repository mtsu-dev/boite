# Third-party notices

Boite includes code ported from the projects below. Each ported file names its
source in a header comment.

## codex-computer-use-mcp

Source: https://github.com/jellyfish-p/codex-computer-use-mcp, a fork of
https://github.com/tmustier/codex-computer-use-mcp.

Ported, without its MCP server and its zod schemas, into the Codex Computer
Use backend of `boite desktop`:

- `packages/contracts/src/codex-computer-use.ts`
- `packages/core/src/desktop/codex-computer-use/` (`detect.ts`, `app-server.ts`,
  `sky-host.ts`, `results.ts`)
- `packages/core/src/platform/code-signature.ts`

```text
MIT License

Copyright (c) 2026 Thomas Mustier

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
