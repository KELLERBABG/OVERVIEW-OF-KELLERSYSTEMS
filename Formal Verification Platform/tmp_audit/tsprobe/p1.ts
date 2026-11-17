class Client { get(): number { return 1; } }

class Api {
  private client: Client;
  constructor(c: Client) { this.client = c; }
  one(options?: { client?: Client }) {
    return (options?.client ?? this.client).get();
  }
  two(options?: { client?: Client }) {
    return (options.client ?? this.client).get();
  }
  three(req: any) {
    return req.get();
  }
}

function fnOne(options: any, fallback: Client) {
  return (options?.client ?? fallback).get();
}
