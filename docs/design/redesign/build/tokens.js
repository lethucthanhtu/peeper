// Neutral + state tokens for the three directions, light and dark. Single source for CSS generation and the contrast check.
const common = {
  light: { ok: '#0E6844', warn: '#865000', bad: '#AE2A2A', off: '#515C6B' },
  dark: { ok: '#3DD68C', warn: '#F5B544', bad: '#F27B7B', off: '#9AA3B1' },
};
const DIR = {
  a: {
    id: 'a', name: 'Hearth', defAccent: 'blue', defTheme: 'light',
    light: { bg: '#F6F3EE', s1: '#FFFFFF', s2: '#EFEBE4', s3: '#E5E0D6', line: '#E2DDD3', lineStrong: '#837C70', text: '#1F1D1A', text2: '#58534A', text3: '#665F55' },
    dark: { bg: '#141517', s1: '#1C1E21', s2: '#25282C', s3: '#2E3238', line: '#2F3338', lineStrong: '#7E8590', text: '#ECEAE6', text2: '#B4B1AA', text3: '#9C998F' },
  },
  b: {
    id: 'b', name: 'Control room', defAccent: 'teal', defTheme: 'dark',
    light: { bg: '#E9EDF2', s1: '#FFFFFF', s2: '#F1F4F8', s3: '#E3E8EE', line: '#D3DAE3', lineStrong: '#78828F', text: '#10151B', text2: '#414B58', text3: '#556070' },
    dark: { bg: '#090B0E', s1: '#0F1318', s2: '#161B22', s3: '#1E252E', line: '#232B35', lineStrong: '#718090', text: '#E7ECF2', text2: '#A6B0BE', text3: '#8893A3' },
  },
  c: {
    id: 'c', name: 'Porch', defAccent: 'coral', defTheme: 'light',
    light: { bg: '#FBF6EE', s1: '#FFFFFF', s2: '#F4ECDF', s3: '#EBE1D0', line: '#E8DECE', lineStrong: '#8A7F70', text: '#241E17', text2: '#574D40', text3: '#675C4D' },
    dark: { bg: '#1A1613', s1: '#241F1A', s2: '#2E2823', s3: '#39322B', line: '#3B342D', lineStrong: '#8C8275', text: '#F4EDE3', text2: '#C2B8A9', text3: '#A59B8C' },
  },
};
const surfaces = theme => [...new Set(Object.values(DIR).flatMap(d => ['bg', 's1', 's2', 's3'].map(k => d[theme][k])))];
module.exports = { DIR, common, surfaces };
