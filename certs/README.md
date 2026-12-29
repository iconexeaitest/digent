# Bundled intermediate certificates

Some portals send only their own certificate and leave out the intermediate that
links it to a trusted root. Windows fetches the missing certificate by itself;
OpenSSL on Linux and in Docker does not, so the connection fails with
"unable to get local issuer certificate". Digent adds the intermediates below to
its HTTP client so those portals can be read with full TLS verification.

| File | Needed by | Issued by | Valid to | SHA-256 |
|------|-----------|-----------|----------|---------|
| sectigo-public-server-authentication-ca-ov-r36.pem | taxinformation.cbic.gov.in (CBIC) | Sectigo Public Server Authentication Root R46 | 21-03-2036 | 65:42:D1:76:BE:D5:0F:19:3C:0C:E2:97:AE:44:EC:D8:A0:A8:6B:EC:2E:DE:68:27:69:34:40:59:B4:E7:85:30 |
| lets-encrypt-yr1.pem | egazette.gov.in (Gazette of India) | ISRG Root YR | 02-09-2028 | 13:94:96:34:D9:9C:D6:FD:6A:A8:0B:C0:34:FE:FA:CC:EB:19:69:FE:EF:98:65:86:71:3E:CD:BB:05:75:8D:3F |
| isrg-root-yr-by-x1.pem | egazette.gov.in | ISRG Root X1 | 02-09-2032 | 07:26:39:D0:B1:40:D5:BF:FA:E1:6A:D9:C3:F6:CC:60:86:04:06:21:F5:1E:E6:1A:6D:46:A8:91:5C:07:CF:76 |

Check a file yourself:

```
openssl x509 -in certs/sectigo-public-server-authentication-ca-ov-r36.pem -noout -subject -issuer -fingerprint -sha256
openssl verify -CAfile /etc/ssl/certs/ca-certificates.crt certs/sectigo-public-server-authentication-ca-ov-r36.pem
```

The certificate's own address (from CBIC's certificate) is
http://crt.sectigo.com/SectigoPublicServerAuthenticationCAOVR36.crt. For other
portals with the same problem, put the PEM in a file and set `[fetch] extra_ca_file`.
