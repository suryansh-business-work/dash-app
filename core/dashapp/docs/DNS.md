# dashapp.cloud DNS (Hostinger)

DNS is hosted at Hostinger (nameservers `*.dns-parking.com`). Server: `148.135.136.107` (VPS srv912221).

## Web (already set)

| Type | Name | Value |
| --- | --- | --- |
| A | `@` | `148.135.136.107` |
| A / CNAME | `www` | `148.135.136.107` |
| A | `mail` | `148.135.136.107` |
| A | `app` | `148.135.136.107` |

## Organization portals

One A record per portal, all to the same server. Once all of them resolve, the next deploy (run the deploy workflow on
`main`) issues the `platform.dashapp.cloud` certificate with Certbot and enables the portals in Nginx.

| Type | Name | Value |
| --- | --- | --- |
| A | `admin` | `148.135.136.107` |
| A | `analytics` | `148.135.136.107` |
| A | `logs` | `148.135.136.107` |
| A | `ai` | `148.135.136.107` |
| A | `integrations` | `148.135.136.107` |
| A | `client` | `148.135.136.107` |
| A | `crm` | `148.135.136.107` |
| A | `marketing` | `148.135.136.107` |
| A | `website` | `148.135.136.107` |
| A | `communications` | `148.135.136.107` |
| A | `finance` | `148.135.136.107` |
| A | `legal` | `148.135.136.107` |
| A | `support` | `148.135.136.107` |
| A | `tech` | `148.135.136.107` |
| A | `developers` | `148.135.136.107` |
| A | `hr` | `148.135.136.107` |
| A | `employee` | `148.135.136.107` |
| A | `ecomm` | `148.135.136.107` |
| A | `uploads` | `148.135.136.107` |
| A | `workflows` | `148.135.136.107` |
| A | `agents` | `148.135.136.107` |
| A | `intel` | `148.135.136.107` |
| A | `localization` | `148.135.136.107` |
| A | `mcp` | `148.135.136.107` |
| A | `tests` | `148.135.136.107` |
| A | `tracker` | `148.135.136.107` |
| A | `bookings` | `148.135.136.107` |
| A | `realstate` | `148.135.136.107` |
| A | `laundry` | `148.135.136.107` |
| A | `pos` | `148.135.136.107` |
| A | `salon` | `148.135.136.107` |
| A | `customers` | `148.135.136.107` |
| A | `dine` | `148.135.136.107` |
| A | `fleet` | `148.135.136.107` |
| A | `inventory` | `148.135.136.107` |
| A | `mobile` | `148.135.136.107` |

## Mail for Mailflare (mail.dashapp.cloud)

Hostinger's parked-domain defaults block all mail and must be replaced: the null MX (`0 .`), SPF `v=spf1 -all` and DMARC `p=reject`.

| Type | Name | Value | Priority / TTL |
| --- | --- | --- | --- |
| MX | `@` | `mail.dashapp.cloud` | 10 |
| TXT | `@` | `v=spf1 ip4:148.135.136.107 mx -all` | 3600 |
| TXT | `mail._domainkey` | `v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA9ex2otZ+fpoo8mnVAaLpZestpspPu/7tOyb5wdYQ10hy3q76+E/KqU+yCFZSesvUxdvmj/s9T/1p/Q/jajzS9mwfuxPCDA2XGmKyIkVjoXEbKCYZ82g9lamW5yWVEt9mhaztQ0a09aKdFaFl2lzNe9rpzFSzDNGNNs5ygPzJsvLQTzkcIGzsYMAjcRil31WUZhwDOfxiAU00WiCNpyogBu+5y5bia4CAVC2JhhT7/2NWtoA8LIXNE6NCyI3PIavhJzEJwXOo8CmkBh+1qXKYhz+gBmGAWVjnpwGQGZv6JFAUvdNL169nu/nwc7fGZIcM4AXiawV35wfemLfB011lFQIDAQAB` | 3600 |
| TXT | `_dmarc` | `v=DMARC1; p=quarantine; rua=mailto:admin@dashapp.cloud; adkim=r; aspf=r` | 3600 |
| CAA | `@` | `0 issue "letsencrypt.org"` | 3600 |

Reverse DNS (PTR), set in hPanel → VPS → Settings → Reverse DNS (or IP address → PTR): `148.135.136.107` → `mail.dashapp.cloud`.

The DKIM key lives in the `dashapp_dkim-keys` Docker volume. If that volume is ever deleted, Postfix generates a new key: read it with
`docker compose exec postfix cat /var/lib/rspamd/dkim/dashapp.cloud.mail.txt` and update the `mail._domainkey` record.

## Check

```sh
nslookup -type=MX dashapp.cloud 8.8.8.8
nslookup -type=TXT mail._domainkey.dashapp.cloud 8.8.8.8
nslookup -type=TXT _dmarc.dashapp.cloud 8.8.8.8
nslookup 148.135.136.107 8.8.8.8      # PTR → mail.dashapp.cloud
```
