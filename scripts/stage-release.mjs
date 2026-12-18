// Use --test-key only for disposable local and CI builds.
import {
  createHash,
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  sign,
  verify,
} from "node:crypto";
import {
  readFileSync,
  mkdirSync,
  copyFileSync,
  readdirSync,
  writeFileSync,
} from "node:fs";
import { basename, join, resolve } from "node:path";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";
const root = fileURLToPath(
  new URL("../platform/public/releases/", import.meta.url),
);
const targets = [
  "rw-linux-x86_64",
  "rw-macos-aarch64",
  "rw-windows-x86_64.exe",
  "rw-linux-aarch64",
  "rw-macos-x86_64",
];
const args = process.argv.slice(2);
const testing = args[0] === "--test-key";
if (testing) args.shift();
const key = testing
  ? generateKeyPairSync("rsa", { modulusLength: 2048 }).privateKey
  : createPrivateKey(
      readFileSync(
        process.env.RW_SIGNING_KEY ||
          join(homedir(), ".config/reworld/release.pem"),
      ),
    );
const pub = createPublicKey(key);
const pem = pub.export({ type: "spki", format: "pem" }).toString().trim();
if (
  !testing &&
  pem !== readFileSync(join(root, "../release-key.pem"), "utf8").trim()
)
  throw Error("Signing key does not match the Reworld public key.");
const { n, e } = pub.export({ format: "jwk" });
const b64 = (v) => Buffer.from(v, "base64url").toString("base64");
const xml =
  "<RSAKeyValue><Modulus>" +
  b64(n) +
  "</Modulus><Exponent>" +
  b64(e) +
  "</Exponent></RSAKeyValue>";
mkdirSync(root, { recursive: true });
for (const src of args) {
  const name = basename(src);
  if (!targets.includes(name)) throw Error("Unsupported target " + name);
  if (resolve(src) !== join(root, name)) copyFileSync(src, join(root, name));
}
const present = readdirSync(root)
  .sort()
  .filter((t) => targets.includes(t));
if (!present.length)
  throw Error("Pass a release binary named " + targets.join(" or "));
const manifest = Buffer.from(
  present
    .map(
      (name) =>
        createHash("sha256")
          .update(readFileSync(join(root, name)))
          .digest("hex") +
        "  " +
        name +
        "\n",
    )
    .join(""),
);
const signature = sign("sha256", manifest, key);
if (!verify("sha256", manifest, pub, signature))
  throw Error("Signature verification failed");
writeFileSync(join(root, "SHA256SUMS"), manifest);
writeFileSync(join(root, "SHA256SUMS.sig"), signature);
for (const [file, publicKey] of [
  ["install.sh", pem],
  ["install.ps1", xml],
]) {
  const template = readFileSync(new URL(file, import.meta.url), "utf8");
  writeFileSync(
    join(root, file),
    template.replace("__RW_PUBLIC_KEY__", publicKey),
  );
}
console.log(testing ? "Test key only" : "Signed", present.join(", "));
