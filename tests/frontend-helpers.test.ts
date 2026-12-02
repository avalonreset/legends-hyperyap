import { describe, it } from 'node:test';
import assert from 'node:assert/strict';

import { formatTime } from '../src/features/home/history/history.helpers.ts';
import { formatData, formatWords } from '../src/features/home/statistics/statistics.helpers.ts';
import { getPixelColor } from '../src/features/home/audio-visualizer/audio-pixel/audio-pixel.helpers.ts';
import { cn } from '../src/components/lib/utils.ts';
import { isMac } from '../src/utils/os.ts';

describe('statistics.helpers', () => {
    it('formats word counts across thresholds and invalid inputs', () => {
        assert.equal(formatWords('-'), '-');
        assert.equal(formatWords('0'), '-');
        assert.equal(formatWords('-10'), '-');
        assert.equal(formatWords('not-a-number'), '-');
        assert.equal(formatWords('42'), '42');
        assert.equal(formatWords('999.4'), '999');
        assert.equal(formatWords('1000'), '1.0K');
        assert.equal(formatWords('2450'), '2.5K');
    });

    it('formats data sizes in MB, GB, and To', () => {
        assert.equal(formatData('-'), '-');
        assert.equal(formatData('0'), '-');
        assert.equal(formatData('NaN'), '-');
        assert.equal(formatData('12.34'), '12.3 MB');
        assert.equal(formatData('250'), '250 MB');
        assert.equal(formatData('1500'), '1.5 GB');
        assert.equal(formatData('125000'), '125 GB');
        assert.equal(formatData('2500000'), '2.5 To');
    });
});

describe('history.helpers', () => {
    it('formats relative timestamps cleanly', () => {
        const nowSeconds = Math.floor(Date.now() / 1000);
        assert.equal(formatTime(nowSeconds - 10), 'Just now');
        assert.equal(formatTime(nowSeconds - 5 * 60), '5m ago');
        assert.equal(formatTime(nowSeconds - 3 * 3600), '3h ago');
        assert.equal(formatTime(nowSeconds - 2 * 86400), '2d ago');
    });
});

describe('audio-pixel.helpers', () => {
    it('returns expected HSL bands by distance and sound state', () => {
        assert.equal(getPixelColor(1, true, false, true), 'hsl(199, 89%, 48%)');
        assert.equal(getPixelColor(2, false, true, false), 'hsl(199, 89%, 48%)');
        assert.equal(getPixelColor(2, false, false, true), 'hsl(239, 84%, 67%)');
        assert.equal(getPixelColor(4, false, false, false), 'hsl(199, 89%, 48%)');
        assert.equal(getPixelColor(5, false, false, false), 'hsl(180, 100%, 50%)');
    });
});

describe('ui and platform utilities', () => {
    it('merges conditional and conflicting tailwind classes via cn', () => {
        const hidden = false;
        assert.equal(cn('px-2', 'py-1', hidden && 'hidden', 'px-4'), 'py-1 px-4');
    });

    it('evaluates isMac safely in headless Node environments without window', () => {
        assert.equal(typeof isMac, 'boolean');
        assert.equal(isMac, false);
    });
});
