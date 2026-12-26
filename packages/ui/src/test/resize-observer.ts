/** A `ResizeObserver` that tells of a box as soon as it is observed, as a browser does in the same frame. The suite's own never calls back. */
export const PromptObserver = class {
  constructor(private readonly heard: () => void) {}
  observe() { this.heard(); }
  unobserve() {}
  disconnect() {}
};
