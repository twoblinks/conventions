// The fixture UI's build (flakeModules.web-ui's check): one page in dist/.
const fs = require("node:fs");

fs.mkdirSync("dist", { recursive: true });
fs.writeFileSync("dist/index.html", "<p>fixture</p>");
