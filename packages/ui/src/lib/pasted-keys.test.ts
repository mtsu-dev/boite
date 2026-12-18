import { expect, test } from 'vitest';
import { pastedKeys } from './pasted-keys';

test('one reference per distinct key, preserving the rest of the paste', () => {
  const key = 'sk-' + 'sample'.repeat(6);
  const detected = pastedKeys(`Use ${key} here.\nAPI_KEY="${key}"\nACCESS_TOKEN='another test value' # local`);
  expect(detected?.values).toEqual([key, 'another test value']);
  expect(detected?.replace(['ref1', 'ref2'])).toBe('Use ref1 here.\nAPI_KEY="ref1"\nACCESS_TOKEN=\'ref2\' # local');
});

const sample = 'sample'.repeat(6);
const prefixes = [
  'sk-', 'sk-ant-api03-', 'sk-proj-', 'sk-or-v1-', 'sk-svcacct-', 'gsk_', 'hf_', 'xai-', 'r8_', 'pplx-', 'tvly-', 'exa-',
  'pcsk_', 'lsv2_', 'nvapi-', 'xoxe-',
  'ghp_', 'gho_', 'ghu_', 'ghs_', 'ghr_', 'github_pat_', 'glpat-', 'gldt-', 'glrt-', 'glcbt-', 'glptt-', 'glsoat-',
  'npm_', 'pypi-', 'nuget_', 'dckr_pat_', 'pul-', 'hvs.', 'hvb.', 'tfp_', 'dop_v1_', 'doo_v1_', 'dor_v1_',
  'vercel_', 'vcp_', 'nfp_', 'flyv1_', 'sb_secret_', 'sbp_', 'ya29.', 'GOCSPX-',
  'sk_live_', 'rk_live_', 'sk_test_', 'rk_test_', 'whsec_', 'sq0atp-', 'sq0csp-', 'shpat_', 'shpca_', 'shppa_', 'shpss_',
  'xoxb-', 'xoxp-', 'xoxa-', 'xoxs-', 'xoxr-', 'xapp-', 'ntn_', 'secret_', 'lin_api_', 're_', 'key-'
];

test.each(prefixes)('detects the full %s token in prose', prefix => {
  const key = prefix + sample;
  expect(pastedKeys(`Use (${key}).`)?.replace(['ref'])).toBe('Use (ref).');
});

test('preserves separators and order for structured tokens and multiline keys', () => {
  const keys = [
    'AKIA' + 'A'.repeat(16), 'ASIA' + 'B'.repeat(16), 'AIza' + 'a'.repeat(35),
    ['M'.repeat(24), 'sample', 'a'.repeat(27)].join('.'), '123456789:' + 'b'.repeat(35),
    ['SG', 'a'.repeat(22), 'b'.repeat(43)].join('.'), ['eyJ' + sample, 'eyJ' + sample, sample].join('.'),
    ['-----BEGIN OPENSSH PRIVATE KEY-----', sample, '-----END OPENSSH PRIVATE KEY-----'].join('\n')
  ];
  const detected = pastedKeys(keys.join(', '));
  expect(detected?.values).toEqual(keys);
  expect(detected?.replace(keys.map((_, i) => '#' + i))).toBe('#0, #1, #2, #3, #4, #5, #6, #7');
});

test.each([
  'Authorization: Bearer %s', '"authorization": "Basic %s"', "curl -H 'X-API-Key: %s'", 'curl --api-key %s',
  'clientSecret="%s"', 'refreshToken: %s', 'AWS_SECRET_ACCESS_KEY=%s', 'aws_session_token = %s',
  'https://example.test/?api_key=%s&debug=true', 'AccountKey=%s;EndpointSuffix=example.test', 'PRIVATE-TOKEN: %s',
  'https://example.test/?key=%s&debug=true', 'https://example.test/?x=1&sig=%s', 'X-Auth-Token: %s', 'Authorization: Bot %s',
  'providerApiKey: "%s"', 'githubToken=%s', 'dbPassword: %s', 'PGPASSWORD=%s', 'SharedAccessKey=%s;',
  'API key: %s', 'Clé API : %s'
])('uses credential context in %s without absorbing delimiters', template => {
  const value = 'opaque+sample/test==';
  const keys = pastedKeys(template.replace('%s', value));
  expect(keys?.values).toEqual([value]);
  expect(keys?.replace(['ref'])).toBe(template.replace('%s', 'ref'));
});

test('protects both parts of an AWS credentials CSV, including the unprefixed secret', () => {
  const id = 'AKIA' + 'A'.repeat(16);
  const secret = 'aB/c+3ZK'.repeat(5);
  expect(pastedKeys(`${id},${secret}`)?.replace(['id', 'key'])).toBe('id,key');
});

test('recognizes dotted keys and keeps punctuation inside passwords', () => {
  const bot = ['O'.repeat(24), 'sample', 'a'.repeat(27)].join('.');
  expect(pastedKeys(`Use ${bot} now`)?.values).toEqual([bot]);
  for (const password of ['Winter2025.Prod', 'Xy7#kq9!Lm2Pw', 'Xy7kq9Lm#2Pw', 'Xy7kq9Lm&2Pw']) {
    expect(pastedKeys('DB_PASSWORD=' + password)?.values).toEqual([password]);
  }
  const login = 'curl -u admin:pass1234 https://example.test postgres://app:pass5678@db.local';
  expect(pastedKeys(login)?.replace(['a', 'b'])).toBe('curl -u admin:a https://example.test postgres://app:b@db.local');
});

test('recognizes lists of unlabeled keys, even from an unknown provider', () => {
  const values = ['a7QMnVhJ38DbYxc45Anz6Rfntcu0mJsK', '0123456789abcdef'.repeat(2)];
  for (const delimiter of ['\r\n', ', ', ' ']) {
    expect(pastedKeys(values.join(delimiter))?.values).toEqual(values);
  }
});

test('protects webhook credentials and bot tokens inside URLs', () => {
  const bot = '123456789:' + 'b'.repeat(35);
  const webhook = 'https://hooks.slack.com/services/' + ['T' + sample, 'B' + sample, sample].join('/');
  const discord = 'https://discord.com/api/webhooks/123456789012345678/' + sample;
  const keys = pastedKeys(`Use ${webhook} or ${discord}, https://api.telegram.org/bot${bot}/getMe`);
  expect(keys?.values).toEqual([webhook, discord, bot]);
  expect(keys?.replace(['a', 'b', 'c'])).toBe('Use a or b, https://api.telegram.org/botc/getMe');
});

test('Bearer prose stays intact without losing header credentials or opaque tokens', () => {
  for (const text of ['uses Bearer authentication', 'Bearer authorization', 'Uses bearer authentication.', 'BEARER authentication']) {
    expect(pastedKeys(text)).toBeNull();
  }
  for (const text of [
    'Authorization: Bearer alphabetic', 'Bearer opaque+sample/test==', 'Bearer ' + sample,
    'Bearer aBcDeFgHiJkLmN', 'bearer ABCDEFGH', 'BEARER AbCdEfGh'
  ]) {
    expect(pastedKeys(text)?.replace(['ref'])).toBe(text.slice(0, text.lastIndexOf(' ') + 1) + 'ref');
  }
});

test('normal prose, identifiers, template variables and refs stay native pastes', () => {
  for (const text of [
    'const token = response.data.token;', 'password: process.env.DB_PASSWORD', 'secret: undefined',
    'token = getToken()', 'password=os.environ["DB_PASSWORD"]',
    'Bearer $MY_TOKEN', 'Authorization: Bearer secret:sec_paste_' + 'a'.repeat(20), 'API_KEY=${MY_TOKEN}',
    '0123456789abcdef'.repeat(2) + '12345678', '2ebdcf0c-8550-49f6-8cd2-2336807f13e7',
    'ThisIsJustALongIdentifierInACodeSample', 'secret:sec_paste_' + 'a'.repeat(20),
    'basic authentication', 'token validation', '/home/ExampleUser/projects/branch1234', 'key=valueAlreadySet',
    're_validate_email_address', 'sk_stream_wait_memory', '.sk-fading-circle-container', 'dbPassword: process.env.DB2_PASSWORD',
    'A long string 1234567890abcdef1234567890abcdef', 'sk-short', 'API_KEY=$MY_API_KEY', 'token=secret:sec_12345678', 'API_KEY=<your-key>']) {
    expect(pastedKeys(text)).toBeNull();
  }
});
