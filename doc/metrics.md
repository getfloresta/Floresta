# Metrics

This project uses [`Prometheus`](https://prometheus.io/) as a monitoring system. To enable it you must build the project with the `metrics` feature enabled:

```sh
# Build florestad and floresta-cli separately
cargo build --release -p florestad --features metrics
cargo build --release -p floresta-cli
```

The easiest way to visualize those metrics is by using some observability graphic tool like [Grafana](https://grafana.com/). To make it easier, you can also straight away use the `contrib/docker/docker-compose.yml` file to spin up an infrastructure that will run the project with Prometheus and Grafana.

The metrics server listens on all interfaces using a network-specific default port:

| Network | Default port |
| --- | ---: |
| Bitcoin | 3333 |
| Testnet | 3334 |
| Testnet4 | 3335 |
| Signet | 3336 |
| Regtest | 3337 |

Use `--metrics-port` to override the default. For example, to listen on port `9400`:

```sh
florestad --metrics-port 9400
```

The bundled Docker Compose stack sets `--metrics-port 3333` so its published port and Prometheus scrape target stay consistent on every network. Standalone runs use the network-specific defaults above.

To run it, first make sure you have [Docker Compose](https://docs.docker.com/compose/) installed and then:

```sh
docker compose -f contrib/docker/docker-compose.yml up -d --build
```

Grafana should now be available to you at http://localhost:3000, with Prometheus already configured as a data source and the Floresta dashboard provisioned at:

http://localhost:3000/d/floresta-node/floresta-node-metrics

The default credentials are `admin` / `grafana`. To change them, set `GF_SECURITY_ADMIN_USER` and `GF_SECURITY_ADMIN_PASSWORD` in your `.env` file (see `contrib/docker/env.docker.sample` and [Running on Different Networks](docker.md#running-on-different-networks)).

The same file has the options to enable anonymous, read-only access to the dashboard. Only enable them if port 3000 is not reachable from outside the host.
