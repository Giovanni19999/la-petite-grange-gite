import { outOfTen, parseScore, scoreText, sourceName } from './scores';

describe('F015 scores', () => {
  it('F015-S03 writes a score out of 10 and on its own scale', () => {
    expect(outOfTen(92)).toBe('9,2/10');
    expect(outOfTen(85, 'en')).toBe('8.5/10');
    expect(outOfTen(100)).toBe('10/10');
    expect(scoreText(460)).toBe('4,6');
    expect(scoreText(482, 'en')).toBe('4.82');
    expect(scoreText(1000)).toBe('10');
  });

  it('reads a score typed by the owners', () => {
    expect(parseScore(' 4,6 ')).toBe(460);
    expect(parseScore('4.82')).toBe(482);
    expect(parseScore('10')).toBe(1000);
    expect(parseScore('4,6/5')).toBeNull();
    expect(parseScore('')).toBeNull();
  });

  it('names the sources', () => {
    expect(sourceName('site', 'en')).toBe('This site');
    expect(sourceName('airbnb')).toBe('Airbnb');
  });
});
