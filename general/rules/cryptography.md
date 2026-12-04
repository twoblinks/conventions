# Cryptography

Where we choose public-key algorithms, use post-quantum ones: ML-KEM for
key exchange, ML-DSA for signatures, as hybrids with a classical algorithm
where the protocol defines one. Where a peer cannot verify ML-DSA: P-384
or RSA with at least 3072 bits. No new standalone X25519, Ed25519 or P-256
keys; where a tool offers nothing else, write down the key and how to
rotate it. Hashes and symmetric ciphers stay. Before choosing an algorithm
or adding a key, read the skill `cryptography`.

Reason: data recorded today can be decrypted once the classical algorithm
falls, and 256-bit elliptic curves may already be weaker than assumed.
