import '@testing-library/jest-dom/vitest';

// jsdom has no canvas or ResizeObserver; the texture engine degrades to plain backgrounds.
HTMLCanvasElement.prototype.getContext = (() => null) as unknown as HTMLCanvasElement['getContext'];
