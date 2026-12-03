// A page-wide event bus: parts of the page that never import each other talk here.

type Listener = (payload: unknown) => void;

class Bus {
  private listeners = new Map<string, Listener[]>();

  on(event: string, listener: Listener): void {
    const known = this.listeners.get(event) ?? [];
    known.push(listener);
    this.listeners.set(event, known);
  }

  emit(event: string, payload?: unknown): void {
    for (const listener of this.listeners.get(event) ?? []) {
      listener(payload);
    }
  }
}

export const bus = new Bus();
