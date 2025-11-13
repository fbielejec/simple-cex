#!/bin/bash

curl -X POST "http://127.0.0.1:3030/order" \
  -H "Content-Type: application/json" \
  -d '{
       "user": "7cb11ca6-6742-4eca-b49f-fb4275b158fc",
       "type": "BUY",
       "token": "SOL",
       "pair_token": "USDC",
       "pair_token_amount": 10000000
      }'
