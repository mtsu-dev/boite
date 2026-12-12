/** A tool's parameters explicitly mark work as detached from the prompt. */
export function backgroundToolLabel(name: string, value: unknown): string | undefined {
  if (typeof value !== 'object' || value === null) return;
  const input = value as Record<string, unknown>;
  if (input['run_in_background'] !== true && input['background'] !== true) return;
  return toolWorkLabel(name, input);
}

export function toolWorkLabel(name: string, input: Record<string, unknown>): string {
  for (const key of ['description', 'command', 'prompt', 'task', 'objective']) {
    const label = input[key];
    if (typeof label === 'string' && label.trim()) return label;
  }
  return name;
}
