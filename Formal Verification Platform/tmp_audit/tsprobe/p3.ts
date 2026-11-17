type Handler2 = (req: Req, res: Res) => void;

function listen2(handler: Handler2) {
  return handler;
}

function caller2() {
  listen2((req, res) => {
    res.end();
  });
}

const listen3 = async (handler: Handler2) => {
  return handler;
};

function caller3() {
  listen3((req, res) => {
    res.end();
  });
}
