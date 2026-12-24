// Holds pi in. Every tool but those of Boite is refused before it would run, and theirs run in the closed room.
const held = JSON.parse(process.env.BOITE_PROTECTED);
const names = held.tools.map((tool) => tool.name);

async function call(id, name, input, signal) {
  const response = await fetch(held.url, {
    method: 'POST',
    headers: {
      authorization: `Bearer ${process.env.BOITE_AGENT_TOKEN}`,
      'content-type': 'application/json',
      accept: 'application/json, text/event-stream',
    },
    body: JSON.stringify({ jsonrpc: '2.0', id, method: 'tools/call', params: { name, arguments: input } }),
    signal,
  });
  if (!response.ok) throw new Error('Protected tool channel refused');
  // A message is one line, among others that only say that the work goes on.
  const lines = (await response.text()).split('\n').filter((line) => line.startsWith('data: '));
  const answer = lines.map((line) => JSON.parse(line.slice('data: '.length))).find((message) => message.id === id);
  if (!answer?.result) throw new Error(answer?.error?.message ?? 'Protected tool channel closed');
  const text = answer.result.content.map((item) => item.text).join('\n');
  if (answer.result.isError) throw new Error(text);
  return text;
}

export default function boiteProtected(pi) {
  for (const { name, description, inputSchema } of held.tools) {
    pi.registerTool({
      name,
      label: name,
      description,
      parameters: inputSchema,
      async execute(id, input, signal) {
        return { content: [{ type: 'text', text: await call(id, name, input, signal) }], details: { protected: true } };
      },
    });
  }
  pi.on('tool_call', ({ toolName }) => {
    if (!names.includes(toolName)) return { block: true, reason: 'Unprotected native or extension tool refused' };
  });
  pi.on('session_start', (_event, ctx) => {
    pi.setActiveTools(names);
    ctx.ui.setStatus('boite:protected', 'ready');
  });
}
