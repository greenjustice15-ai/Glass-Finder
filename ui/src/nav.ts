// Navigation history (HIST-009): Back (Alt+Left), Forward (Alt+Right) and
// Home (Alt+Home) over the searches the window showed.

export class NavHistory<T> {
  private items: T[] = [];
  private at = -1;

  constructor(
    private readonly same: (a: T, b: T) => boolean,
    private readonly max = 100,
  ) {}

  /** Records a state the window now shows. A state equal to the current one
   * is not recorded again; anything after the current position is dropped. */
  push(state: T): void {
    const cur = this.items[this.at];
    if (cur !== undefined && this.same(cur, state)) return;
    this.items = this.items.slice(0, this.at + 1);
    this.items.push(state);
    if (this.items.length > this.max) this.items.shift();
    this.at = this.items.length - 1;
  }

  canBack(): boolean {
    return this.at > 0;
  }

  canForward(): boolean {
    return this.at < this.items.length - 1;
  }

  back(): T | undefined {
    if (!this.canBack()) return undefined;
    this.at -= 1;
    return this.items[this.at];
  }

  forward(): T | undefined {
    if (!this.canForward()) return undefined;
    this.at += 1;
    return this.items[this.at];
  }
}
