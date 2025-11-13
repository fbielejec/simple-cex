#!/bin/bash

curl -X POST "https://app.universal.xyz/api/v1/quote" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json" \
  -d '{
    "type": "BUY",
    "token": "SOL",
    "pair_token": "USDC",
    "blockchain": "BASE",
    "pair_token_amount": "10000000",
    "user_address": "0x1c6748e331af29c2c760cb2ac79fe73c71739022"
  }'

# {   "type":"BUY",
#     "token":"SOL",
#     "pair_token":"USDC",
#     "blockchain":"BASE",
#     "pair_token_amount":"10000000",
#     "user_address":"0x1c6748e331af29c2c760cb2ac79fe73c71739022",
#     "token_amount":"63564383950551510",
#     "transaction":"",
#     "deadline":"1763035190",
#     "merchant_address":"0xfDC5a256305e0911346E1524f0eEDD57f3695DdF",
#     "merchant_id":"83c9fcf2-5d8e-45bc-b918-ddde3e49a406",
#     "gas_fee_nominal":"0",
#      "gas_fee_dollars":0,
#     "relayer_nonce":8565713909913837,
#     "mode":"DIRECT",
#     "exchange_rate_usd":157.32080417516946
# }

# curl -X POST "https://app.universal.xyz/api/v1/quote" \
#   -H "Content-Type: application/json" \
#   -H "Accept: application/json" \
#   -d '{
#     "type": "SELL",
#     "token": "SOL",
#     "pair_token": "USDC",
#     "blockchain": "BASE",
#     "token_amount": "10000000000000000",
#     "user_address": "0x1c6748e331af29c2c760cb2ac79fe73c71739022"
#   }'

# {
#   "type":"SELL",
#   "token":"SOL",
#   "pair_token":"USDC",
#   "blockchain":"BASE",
#   "token_amount":"10000000000000000",
#   "user_address":"0x1c6748e331af29c2c760cb2ac79fe73c71739022",
#   "pair_token_amount":"1379544",
#   "transaction":"",
#   "deadline":"1763215870",
#   "merchant_address":"0xfDC5a256305e0911346E1524f0eEDD57f3695DdF",
#   "merchant_id":"83c9fcf2-5d8e-45bc-b918-ddde3e49a406",
#   "gas_fee_nominal":"0",
#   "gas_fee_dollars":0,
#   "relayer_nonce":8744636969746857,
#   "mode":"DIRECT",
#   "exchange_rate_usd":137.95440000000002
# }

