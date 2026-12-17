import { expect, test } from 'vitest';
import { pastedKeys } from './pasted-keys';

test('one reference per distinct key, preserving the rest of the paste', () => {
  const key = 'sk-' + 'sample'.repeat(6);
  const detected = pastedKeys(`Use ${key} here.\nAPI_KEY="${key}"\nACCESS_TOKEN='another test value' # local`);
  expect(detected?.values).toEqual([key, 'another test value']);
  expect(detected?.replace(['ref1', 'ref2'])).toBe('Use ref1 here.\nAPI_KEY="ref1"\nACCESS_TOKEN=\'ref2\' # local');
});

test('common token formats trigger without a variable name', () => {
  for (const value of ['sk-ant-', 'sk-proj-', 'ghp_', 'github_pat_', 'sk_live_'].map(prefix => prefix + 'sample'.repeat(6))
    .concat('AKIA' + 'A'.repeat(16), ['M'.repeat(24), 'sample', 'a'.repeat(27)].join('.'))) {
    expect(pastedKeys(value)?.replace(['ref'])).toBe('ref');
  }
});

test('normal prose, identifiers, template variables and refs stay native pastes', () => {
  for (const text of [
    'const token = response.data.token;', 'password: process.env.DB_PASSWORD', 'secret: undefined',
    'token = getToken()', 'password=os.environ["DB_PASSWORD"]',
    'A long string 1234567890abcdef1234567890abcdef', 'sk-short', 'API_KEY=$MY_API_KEY', 'token=secret:sec_12345678', 'API_KEY=<your-key>']) {
    expect(pastedKeys(text)).toBeNull();
  }
});
