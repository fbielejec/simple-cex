.PHONY: help
help: # Show help for each of the Makefile recipes
	@grep -E '^[a-zA-Z0-9 -]+:.*#'  Makefile | sort | while read -r l; do printf "\033[1;32m$$(echo $$l | cut -f 1 -d':')\033[00m:$$(echo $$l | cut -f 2- -d'#')\n"; done

.PHONY: watch
watch: # Watcher on the changes
watch:
	cargo watch -s "cargo check" -c

.PHONY: run-nodev
run-nodev: # Run process without the dev flag (untested)
run-nodev:
	RUST_LOG=info cargo run --no-default-features

.PHONY: build
build: # Run process (uses default dev compilation flag)
build:
	docker build -t fbielejec/simplecex -f Dockerfile .

.PHONY: run-docker
run-docker: # Run process inside a docker ocntainer
run-docker: build
	docker-compose -f docker_compose.yml up

.PHONY: clean-logs
clean-logs: # Remove all logs
clean-logs:
	-rm -rf logs/

.PHONY: run
run: # Run process (uses default dev compilation flag)
run: clean-logs
	RUST_LOG=info cargo run

.PHONY: sell-sol
sell-sol: # post an order to sell SOL for USDC
sell-sol:
	./scripts/post_sell_SOL.sh

.PHONY: buy-sol
buy-sol: # post an order to buy SOL for USDC
buy-sol:
	./scripts/post_buy_SOL.sh

.PHONY: get-user
get-user: # get a user from the DB
get-user:
	./scripts/get_user.sh

.PHONY: build-prometheus
build-prometheus: # build prometheus docker image
build-prometheus:
	cd prometheus && docker build -t simplecex/prometheus .

.PHONY: run-prometheus
run-prometheus: # run prometheus
run-prometheus: build-prometheus
	docker run -p 9090:9090 --network=host simplecex/prometheus
