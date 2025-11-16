# SimpleCex

POC of a CEX that uses [UniversalAPI]() as it's order book (DEX inside CEX).
Currently supports only uSOL <-> USDC trading on BASE.

Process has a basic recovery from the most common errors as well as a rudimentary re-org protection.

# Instructions

1.  **Start process:** `make run`
2.  **Query user:** `make get-user`
3.  **Create BUY order for uSOL:** `make buy-sol`
4.  **Create SELL order for uSOL:** `make sell-sol`

# Components overview

![alt text](https://github.com/fbielejec/simple-cex/blob/main/docs/architecture_diagram.png "Architecture")

# Observability

- [tracing based logging](https://github.com/tokio-rs/tracing) crate is used for logging.
 - basic stdout output for development purposes.
 - rolling JSON file logs that can be consumed by any log aggregation service (CloudWatch, ElasticSearch/Kibana stack ...)
- monitoring: basic endpoint statistics collected via [prometheus](https://docs.rs/prometheus/latest/prometheus/) crate
  - /metrics endpoint
  - [Prometheus](https://prometheus.io/) configured for vizualizing

# Deployment

You can build a docker container with:

```
make build
```
