import { expect, test } from 'vitest';
import { modelLogoId, modelMakerName } from './provider-logos';

test('a model shows the mark of its maker, whichever harness runs it', () => {
  expect(modelLogoId('opencode', 'anthropic/claude-opus-5-5')).toBe('claude');
  expect(modelLogoId('claude', 'gpt-6.1-sol')).toBe('codex');
  expect(modelLogoId('opencode', 'openai/o4-mini')).toBe('codex');
  expect(modelLogoId('opencode', 'xai/grok-5')).toBe('grok');
  expect(modelLogoId('opencode', 'mistral-work/codestral-latest')).toBe('vibe');
  expect(modelLogoId('opencode', 'openrouter/mistralai/devstral-medium')).toBe('vibe');
  expect(modelLogoId('opencode', 'opencode_go/deepseek-v4.1-flash')).toBe('dsh');
  expect(modelLogoId('dsh', 'opencode_go/deepseek-v4.1-flash')).toBe('dsh');
  // Nothing recognised, or the provider's default model: the harness's own mark.
  expect(modelLogoId('opencode', 'moonshot/kimi-k3')).toBe('opencode');
  expect(modelLogoId('pi', null)).toBe('pi');
  // The mark's label names the maker only when it is not the harness itself.
  expect(modelMakerName('claude', 'opencode')).toBe('Anthropic');
  expect(modelMakerName('claude', 'claude')).toBeNull();
  expect(modelMakerName('vibe', 'opencode')).toBe('Mistral');
  expect(modelMakerName('vibe', 'vibe')).toBeNull();
  expect(modelMakerName('dsh', 'opencode')).toBe('DeepSeek');
  expect(modelMakerName('dsh', 'dsh')).toBeNull();
});
