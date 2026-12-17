import { expect, test } from 'vitest';
import { modelLogoId, modelMakerName, providerLogoOf } from './provider-logos';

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

test('a gateway route its owner named shows the mark of the service it reaches', () => {
  // The route's id is the owner's word, so the name the gateway reads from the service decides.
  expect(providerLogoOf('mistral-work', 'Mistral')).toBe(providerLogoOf('vibe'));
  expect(providerLogoOf('mistral-work', 'Mistral Vibe')).toBe(providerLogoOf('vibe'));
  expect(providerLogoOf('router', 'OpenRouter')).not.toBeNull();
  expect(providerLogoOf('router', 'OpenRouter')).toBe(providerLogoOf('openrouter'));
  expect(providerLogoOf('mistral')).toBe(providerLogoOf('vibe'));
  expect(providerLogoOf('dsh')).not.toBeNull();
  expect(providerLogoOf('deepseek')).toBe(providerLogoOf('dsh'));
  // An id with a mark keeps it whatever it is called, and a service with no mark here draws none.
  expect(providerLogoOf('claude', 'Mistral')).toBe(providerLogoOf('claude'));
  expect(providerLogoOf('refuseless', 'Refuseless')).toBeNull();
  expect(providerLogoOf('work', 'Mistralish')).toBeNull();
});
