# photonllm.ai leaderboard

A static site that ranks LLM APIs by measured speed. Every few hours a GitHub Actions job benchmarks each endpoint in [`fleet.yaml`](fleet.yaml) with the same profile, appends the results to the `leaderboard-data` branch, renders the site with `photonllm site build`, and pushes it to the `site` branch. Any static host can serve that branch; this guide uses Cloudflare Pages.

## Preview locally (no keys needed)

```bash
photonllm mock --addr 127.0.0.1:8089                     # fake providers
photonllm fleet run leaderboard/fleet.mock.yaml --data leaderboard/demo-data
photonllm site build leaderboard/fleet.mock.yaml --data leaderboard/demo-data --out site --base-url http://127.0.0.1:8090
photonllm site serve --dir site --addr 127.0.0.1:8090    # open http://127.0.0.1:8090
```

Run `fleet run` a few times to get history for the charts. The mock reads latency from the model name: `ttft120` means a 120 ms first token, `itl8` means 8 ms between tokens.

## Go live

1. **Add endpoints.** In `fleet.yaml`, set `model` to a current model id from the provider's docs and set `enabled: true`. Check that the provider's terms allow publishing benchmark results.
2. **Add keys as repository secrets.** On GitHub, go to Settings → Secrets and variables → Actions → New repository secret. Use the same name as `api_key_env`, e.g. `GROQ_API_KEY`. A new provider also needs its variable added to the `env:` block in `.github/workflows/leaderboard.yml`.
3. **Run it once.** Go to Actions → leaderboard → Run workflow. This creates the `leaderboard-data` and `site` branches.
4. **Connect Cloudflare Pages.** In the Cloudflare dashboard, go to Workers & Pages → Create → Pages → Connect to Git, and pick `vinayK34/photonllm`.
   - Production branch: `site`
   - Build command: *(empty)*
   - Build output directory: `/`
5. **Add the domain.** In the Pages project, go to Custom domains and add `photonllm.ai` (and `www.photonllm.ai`). If the domain's DNS is on Cloudflare, the records are created for you; HTTPS is automatic.
6. **Tell search engines.** Submit `https://photonllm.ai/sitemap.xml` in Google Search Console and Bing Webmaster Tools.

## Cost and schedule

The site itself is free to host. You pay each provider for the benchmark requests: profile tokens × requests × entries × 4 runs a day. Start with free tiers and short outputs. Change the schedule with the `cron` line in the workflow.

## Rules that keep the leaderboard credible

- Never rename an entry `id`: it is the page URL.
- Sponsored placements (`site.sponsor`) are always labeled and never affect measurements or ranking order.
- History is append-only. To correct a bad run, add a note in the methodology rather than rewriting data.
