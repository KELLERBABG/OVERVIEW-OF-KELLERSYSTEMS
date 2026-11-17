interface Res { end(): void; }
interface Req { readonly query: object; }

function annotated(res: Res) {
  res.end();
}

function unannotated(res) {
  res.end();
}

const arrow = (req: Req, res: Res) => {
  res.end();
};

function takesHandler(handler: (req: Req, res: Res) => void) {
  return handler;
}

function caller() {
  takesHandler((req, res) => {
    res.end();
  });
}
