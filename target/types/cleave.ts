/**
 * Program IDL in camelCase format in order to be used in JS/TS.
 *
 * Note that this is only a type helper and is not the actual IDL. The original
 * IDL can be found at `target/idl/cleave.json`.
 */
export type Cleave = {
  "address": "CLVESRs3BJ2eefB5fwgPQFog7KCxmPYMPZ5TSQNjuBXy",
  "metadata": {
    "name": "cleave",
    "version": "0.1.0",
    "spec": "0.1.0",
    "description": "Created with Anchor"
  },
  "instructions": [
    {
      "name": "adminNukeMarket",
      "docs": [
        "Admin-only force-close for wedged markets where positions are permanently",
        "stuck delegated. Zeroes OI, drains the vault, and closes the order_book.",
        "After this, `close_market` can proceed normally."
      ],
      "discriminator": [
        183,
        199,
        131,
        102,
        221,
        180,
        111,
        210
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "writable": true,
          "relations": [
            "orderBook"
          ]
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "vault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "adminToken",
          "writable": true
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": []
    },
    {
      "name": "cancelOrder",
      "discriminator": [
        95,
        129,
        237,
        240,
        8,
        49,
        223,
        132
      ],
      "accounts": [
        {
          "name": "trader",
          "signer": true
        },
        {
          "name": "orderBook",
          "writable": true
        },
        {
          "name": "position",
          "writable": true
        }
      ],
      "args": [
        {
          "name": "clientOrderId",
          "type": "u64"
        }
      ]
    },
    {
      "name": "claimFees",
      "discriminator": [
        82,
        251,
        233,
        156,
        12,
        52,
        184,
        202
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "relations": [
            "orderBook"
          ]
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "adminToken",
          "writable": true
        },
        {
          "name": "vault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": []
    },
    {
      "name": "closeInsurance",
      "discriminator": [
        115,
        105,
        38,
        229,
        162,
        76,
        69,
        10
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market"
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "adminToken",
          "docs": [
            "Admin's token account that absorbs any leftover insurance balance."
          ],
          "writable": true
        },
        {
          "name": "insurance",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  105,
                  110,
                  115,
                  117,
                  114,
                  97,
                  110,
                  99,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": []
    },
    {
      "name": "closeMark",
      "discriminator": [
        181,
        72,
        79,
        5,
        157,
        173,
        21,
        5
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "relations": [
            "mark"
          ]
        },
        {
          "name": "mark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "closeMarket",
      "discriminator": [
        88,
        154,
        248,
        186,
        48,
        14,
        123,
        244
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "writable": true
        },
        {
          "name": "vault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": []
    },
    {
      "name": "closeObservations",
      "discriminator": [
        191,
        194,
        165,
        242,
        159,
        230,
        98,
        1
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "relations": [
            "observations"
          ]
        },
        {
          "name": "observations",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  114,
                  97,
                  99,
                  108,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "closeOrderBook",
      "discriminator": [
        219,
        134,
        73,
        219,
        180,
        7,
        94,
        206
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "relations": [
            "orderBook"
          ]
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "closePortfolio",
      "discriminator": [
        2,
        204,
        2,
        127,
        139,
        69,
        76,
        6
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true
        },
        {
          "name": "destination",
          "writable": true
        },
        {
          "name": "portfolio",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  114,
                  116,
                  102,
                  111,
                  108,
                  105,
                  111
                ]
              },
              {
                "kind": "account",
                "path": "portfolio.owner",
                "account": "portfolio"
              },
              {
                "kind": "account",
                "path": "portfolio.underlying",
                "account": "portfolio"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "closePosition",
      "discriminator": [
        123,
        134,
        81,
        0,
        49,
        68,
        98,
        98
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true,
          "relations": [
            "position"
          ]
        },
        {
          "name": "market",
          "relations": [
            "position"
          ]
        },
        {
          "name": "destination",
          "docs": [
            "the original admin; the test harness uses the same key for payer/admin."
          ],
          "writable": true
        },
        {
          "name": "position",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  115,
                  105,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "closeScheduler",
      "discriminator": [
        255,
        148,
        233,
        198,
        134,
        109,
        50,
        253
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "relations": [
            "scheduler"
          ]
        },
        {
          "name": "scheduler",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  99,
                  104,
                  101,
                  100,
                  117,
                  108,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "closeSettlement",
      "discriminator": [
        45,
        247,
        83,
        183,
        24,
        102,
        0,
        68
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "relations": [
            "settlement"
          ]
        },
        {
          "name": "settlement",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  101,
                  116,
                  116,
                  108,
                  101,
                  109,
                  101,
                  110,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "closeWrite",
      "discriminator": [
        137,
        87,
        124,
        210,
        230,
        208,
        219,
        158
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true,
          "relations": [
            "position"
          ]
        },
        {
          "name": "market",
          "relations": [
            "position"
          ]
        },
        {
          "name": "position",
          "writable": true
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "commitBook",
      "discriminator": [
        97,
        13,
        159,
        245,
        44,
        27,
        66,
        174
      ],
      "accounts": [
        {
          "name": "payer",
          "writable": true,
          "signer": true
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "order_book.market",
                "account": "orderBook"
              }
            ]
          }
        },
        {
          "name": "magicProgram",
          "address": "Magic11111111111111111111111111111111111111"
        },
        {
          "name": "magicContext",
          "writable": true,
          "address": "MagicContext1111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "commitMark",
      "discriminator": [
        136,
        100,
        184,
        127,
        249,
        43,
        134,
        104
      ],
      "accounts": [
        {
          "name": "payer",
          "writable": true,
          "signer": true
        },
        {
          "name": "mark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "mark.market",
                "account": "markState"
              }
            ]
          }
        },
        {
          "name": "magicProgram",
          "address": "Magic11111111111111111111111111111111111111"
        },
        {
          "name": "magicContext",
          "writable": true,
          "address": "MagicContext1111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "commitPosition",
      "discriminator": [
        81,
        180,
        68,
        206,
        28,
        149,
        221,
        22
      ],
      "accounts": [
        {
          "name": "payer",
          "writable": true,
          "signer": true
        },
        {
          "name": "position",
          "writable": true
        },
        {
          "name": "magicProgram",
          "address": "Magic11111111111111111111111111111111111111"
        },
        {
          "name": "magicContext",
          "writable": true,
          "address": "MagicContext1111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "crankTick",
      "discriminator": [
        150,
        187,
        23,
        252,
        153,
        201,
        51,
        133
      ],
      "accounts": [
        {
          "name": "cranker",
          "docs": [
            "Permissionless: anyone (a keeper or the ER auto-cranker) may tick."
          ],
          "signer": true
        },
        {
          "name": "market",
          "relations": [
            "scheduler",
            "observations",
            "mark"
          ]
        },
        {
          "name": "scheduler",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  99,
                  104,
                  101,
                  100,
                  117,
                  108,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "oracle"
        },
        {
          "name": "observations",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  114,
                  97,
                  99,
                  108,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "mark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": [
        {
          "name": "ivBps",
          "type": "u32"
        }
      ]
    },
    {
      "name": "delegateBook",
      "discriminator": [
        175,
        120,
        231,
        223,
        36,
        212,
        159,
        143
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market"
        },
        {
          "name": "bufferOrderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "orderBook"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                168,
                110,
                131,
                99,
                243,
                0,
                163,
                79,
                168,
                89,
                172,
                178,
                129,
                162,
                186,
                230,
                193,
                38,
                154,
                61,
                142,
                113,
                236,
                21,
                205,
                131,
                81,
                41,
                191,
                49,
                141,
                140
              ]
            }
          }
        },
        {
          "name": "delegationRecordOrderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  100,
                  101,
                  108,
                  101,
                  103,
                  97,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "orderBook"
              }
            ],
            "program": {
              "kind": "account",
              "path": "delegationProgram"
            }
          }
        },
        {
          "name": "delegationMetadataOrderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  100,
                  101,
                  108,
                  101,
                  103,
                  97,
                  116,
                  105,
                  111,
                  110,
                  45,
                  109,
                  101,
                  116,
                  97,
                  100,
                  97,
                  116,
                  97
                ]
              },
              {
                "kind": "account",
                "path": "orderBook"
              }
            ],
            "program": {
              "kind": "account",
              "path": "delegationProgram"
            }
          }
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "ownerProgram",
          "address": "CLVESRs3BJ2eefB5fwgPQFog7KCxmPYMPZ5TSQNjuBXy"
        },
        {
          "name": "delegationProgram",
          "address": "DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "delegateMark",
      "discriminator": [
        75,
        108,
        83,
        103,
        152,
        161,
        252,
        46
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market"
        },
        {
          "name": "bufferMark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "mark"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                168,
                110,
                131,
                99,
                243,
                0,
                163,
                79,
                168,
                89,
                172,
                178,
                129,
                162,
                186,
                230,
                193,
                38,
                154,
                61,
                142,
                113,
                236,
                21,
                205,
                131,
                81,
                41,
                191,
                49,
                141,
                140
              ]
            }
          }
        },
        {
          "name": "delegationRecordMark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  100,
                  101,
                  108,
                  101,
                  103,
                  97,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "mark"
              }
            ],
            "program": {
              "kind": "account",
              "path": "delegationProgram"
            }
          }
        },
        {
          "name": "delegationMetadataMark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  100,
                  101,
                  108,
                  101,
                  103,
                  97,
                  116,
                  105,
                  111,
                  110,
                  45,
                  109,
                  101,
                  116,
                  97,
                  100,
                  97,
                  116,
                  97
                ]
              },
              {
                "kind": "account",
                "path": "mark"
              }
            ],
            "program": {
              "kind": "account",
              "path": "delegationProgram"
            }
          }
        },
        {
          "name": "mark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "ownerProgram",
          "address": "CLVESRs3BJ2eefB5fwgPQFog7KCxmPYMPZ5TSQNjuBXy"
        },
        {
          "name": "delegationProgram",
          "address": "DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "delegatePosition",
      "discriminator": [
        194,
        231,
        117,
        130,
        72,
        142,
        185,
        112
      ],
      "accounts": [
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "market"
        },
        {
          "name": "bufferPosition",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "position"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                168,
                110,
                131,
                99,
                243,
                0,
                163,
                79,
                168,
                89,
                172,
                178,
                129,
                162,
                186,
                230,
                193,
                38,
                154,
                61,
                142,
                113,
                236,
                21,
                205,
                131,
                81,
                41,
                191,
                49,
                141,
                140
              ]
            }
          }
        },
        {
          "name": "delegationRecordPosition",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  100,
                  101,
                  108,
                  101,
                  103,
                  97,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "position"
              }
            ],
            "program": {
              "kind": "account",
              "path": "delegationProgram"
            }
          }
        },
        {
          "name": "delegationMetadataPosition",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  100,
                  101,
                  108,
                  101,
                  103,
                  97,
                  116,
                  105,
                  111,
                  110,
                  45,
                  109,
                  101,
                  116,
                  97,
                  100,
                  97,
                  116,
                  97
                ]
              },
              {
                "kind": "account",
                "path": "position"
              }
            ],
            "program": {
              "kind": "account",
              "path": "delegationProgram"
            }
          }
        },
        {
          "name": "position",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  115,
                  105,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              }
            ]
          }
        },
        {
          "name": "ownerProgram",
          "address": "CLVESRs3BJ2eefB5fwgPQFog7KCxmPYMPZ5TSQNjuBXy"
        },
        {
          "name": "delegationProgram",
          "address": "DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "deposit",
      "discriminator": [
        242,
        35,
        198,
        137,
        82,
        225,
        242,
        182
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true,
          "relations": [
            "position"
          ]
        },
        {
          "name": "market",
          "relations": [
            "position"
          ]
        },
        {
          "name": "position",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  115,
                  105,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              }
            ]
          }
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "ownerToken",
          "writable": true
        },
        {
          "name": "vault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "exerciseLong",
      "discriminator": [
        240,
        99,
        199,
        89,
        75,
        171,
        8,
        164
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true,
          "relations": [
            "position"
          ]
        },
        {
          "name": "market",
          "writable": true,
          "relations": [
            "orderBook",
            "settlement",
            "position"
          ]
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "settlement",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  101,
                  116,
                  116,
                  108,
                  101,
                  109,
                  101,
                  110,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "position",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  115,
                  105,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              }
            ]
          }
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "ownerToken",
          "writable": true
        },
        {
          "name": "vault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": []
    },
    {
      "name": "forceSettle",
      "docs": [
        "Admin-only settle at an explicit price, bypassing the TWAP-sample",
        "requirement; for markets that can never satisfy `settle_expiry`."
      ],
      "discriminator": [
        201,
        10,
        239,
        245,
        47,
        198,
        225,
        204
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "writable": true,
          "relations": [
            "settlement",
            "orderBook"
          ]
        },
        {
          "name": "settlement",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  101,
                  116,
                  116,
                  108,
                  101,
                  109,
                  101,
                  110,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "orderBook",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": [
        {
          "name": "finalMark",
          "type": "u64"
        }
      ]
    },
    {
      "name": "fundInsurance",
      "discriminator": [
        58,
        216,
        37,
        162,
        201,
        50,
        20,
        66
      ],
      "accounts": [
        {
          "name": "funder",
          "signer": true
        },
        {
          "name": "market"
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "funderToken",
          "writable": true
        },
        {
          "name": "insurance",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  105,
                  110,
                  115,
                  117,
                  114,
                  97,
                  110,
                  99,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "initializeInsurance",
      "discriminator": [
        162,
        11,
        14,
        26,
        166,
        5,
        99,
        45
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market"
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "insurance",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  105,
                  110,
                  115,
                  117,
                  114,
                  97,
                  110,
                  99,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "rent",
          "address": "SysvarRent111111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializeMark",
      "discriminator": [
        201,
        217,
        33,
        141,
        49,
        80,
        51,
        217
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market"
        },
        {
          "name": "mark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializeMarket",
      "discriminator": [
        35,
        35,
        189,
        193,
        155,
        48,
        170,
        203
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "market",
          "writable": true
        },
        {
          "name": "vault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "oracle"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "rent",
          "address": "SysvarRent111111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "underlying",
          "type": "pubkey"
        },
        {
          "name": "strike",
          "type": "u64"
        },
        {
          "name": "expiryTs",
          "type": "i64"
        },
        {
          "name": "kind",
          "type": {
            "defined": {
              "name": "optionKind"
            }
          }
        },
        {
          "name": "oracleFeedId",
          "type": {
            "array": [
              "u8",
              32
            ]
          }
        },
        {
          "name": "contractSize",
          "type": "u64"
        },
        {
          "name": "twapWindow",
          "type": "i64"
        },
        {
          "name": "oracleMaxConfidenceBps",
          "type": "u16"
        },
        {
          "name": "feeBps",
          "type": "u16"
        }
      ]
    },
    {
      "name": "initializeOracle",
      "discriminator": [
        144,
        223,
        131,
        120,
        196,
        253,
        181,
        99
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market"
        },
        {
          "name": "observations",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  114,
                  97,
                  99,
                  108,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializeOrderBook",
      "discriminator": [
        93,
        233,
        9,
        128,
        33,
        199,
        152,
        88
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market"
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializePortfolio",
      "discriminator": [
        122,
        177,
        206,
        169,
        129,
        85,
        26,
        192
      ],
      "accounts": [
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "portfolio",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  114,
                  116,
                  102,
                  111,
                  108,
                  105,
                  111
                ]
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "arg",
                "path": "underlying"
              }
            ]
          }
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "underlying",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "initializePosition",
      "discriminator": [
        219,
        192,
        234,
        71,
        190,
        191,
        102,
        80
      ],
      "accounts": [
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "market"
        },
        {
          "name": "position",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  115,
                  105,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              }
            ]
          }
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializeScheduler",
      "discriminator": [
        193,
        161,
        71,
        139,
        13,
        87,
        201,
        222
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market"
        },
        {
          "name": "scheduler",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  99,
                  104,
                  101,
                  100,
                  117,
                  108,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializeSettlement",
      "discriminator": [
        191,
        74,
        191,
        116,
        131,
        68,
        90,
        214
      ],
      "accounts": [
        {
          "name": "admin",
          "writable": true,
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market"
        },
        {
          "name": "settlement",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  101,
                  116,
                  116,
                  108,
                  101,
                  109,
                  101,
                  110,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "liquidate",
      "discriminator": [
        223,
        179,
        226,
        125,
        48,
        46,
        39,
        74
      ],
      "accounts": [
        {
          "name": "keeper",
          "signer": true
        },
        {
          "name": "market",
          "relations": [
            "mark",
            "position"
          ]
        },
        {
          "name": "mark",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "position",
          "writable": true
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "insurance",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  105,
                  110,
                  115,
                  117,
                  114,
                  97,
                  110,
                  99,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "vault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "keeperToken",
          "writable": true
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": []
    },
    {
      "name": "matchOrder",
      "discriminator": [
        95,
        230,
        21,
        6,
        114,
        23,
        41,
        111
      ],
      "accounts": [
        {
          "name": "cranker",
          "signer": true
        },
        {
          "name": "orderBook",
          "writable": true
        },
        {
          "name": "bidPosition",
          "writable": true
        },
        {
          "name": "askPosition",
          "writable": true
        },
        {
          "name": "market",
          "docs": [
            "Optional: pass (market, mark) to remargin the matched short in real time."
          ],
          "optional": true
        },
        {
          "name": "mark",
          "optional": true
        }
      ],
      "args": []
    },
    {
      "name": "placeMarketOrder",
      "discriminator": [
        90,
        118,
        192,
        252,
        192,
        99,
        39,
        145
      ],
      "accounts": [
        {
          "name": "trader",
          "signer": true
        },
        {
          "name": "orderBook",
          "writable": true
        },
        {
          "name": "position",
          "writable": true
        },
        {
          "name": "market",
          "docs": [
            "Optional: pass (market, mark) to remargin matched shorts in real time.",
            "They occupy fixed account slots before any `remaining_accounts`."
          ],
          "optional": true
        },
        {
          "name": "mark",
          "optional": true
        }
      ],
      "args": [
        {
          "name": "side",
          "type": {
            "defined": {
              "name": "side"
            }
          }
        },
        {
          "name": "amount",
          "type": "u64"
        },
        {
          "name": "worstPrice",
          "type": "u64"
        }
      ]
    },
    {
      "name": "placeOrder",
      "discriminator": [
        51,
        194,
        155,
        175,
        109,
        130,
        96,
        106
      ],
      "accounts": [
        {
          "name": "trader",
          "signer": true
        },
        {
          "name": "orderBook",
          "writable": true
        },
        {
          "name": "position",
          "writable": true
        }
      ],
      "args": [
        {
          "name": "side",
          "type": {
            "defined": {
              "name": "side"
            }
          }
        },
        {
          "name": "orderType",
          "type": {
            "defined": {
              "name": "orderType"
            }
          }
        },
        {
          "name": "amount",
          "type": "u64"
        },
        {
          "name": "price",
          "type": "u64"
        },
        {
          "name": "clientOrderId",
          "type": "u64"
        }
      ]
    },
    {
      "name": "processUndelegation",
      "discriminator": [
        196,
        28,
        41,
        206,
        48,
        37,
        51,
        167
      ],
      "accounts": [
        {
          "name": "baseAccount",
          "writable": true
        },
        {
          "name": "buffer"
        },
        {
          "name": "payer",
          "writable": true
        },
        {
          "name": "systemProgram"
        }
      ],
      "args": [
        {
          "name": "accountSeeds",
          "type": {
            "vec": "bytes"
          }
        }
      ]
    },
    {
      "name": "recordOracleSample",
      "discriminator": [
        200,
        34,
        175,
        250,
        43,
        54,
        40,
        15
      ],
      "accounts": [
        {
          "name": "cranker",
          "signer": true
        },
        {
          "name": "market",
          "relations": [
            "observations"
          ]
        },
        {
          "name": "oracle"
        },
        {
          "name": "observations",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  114,
                  97,
                  99,
                  108,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "releaseCollateral",
      "discriminator": [
        40,
        255,
        12,
        218,
        249,
        197,
        179,
        160
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true,
          "relations": [
            "position"
          ]
        },
        {
          "name": "market",
          "writable": true,
          "relations": [
            "orderBook",
            "settlement",
            "position"
          ]
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "settlement",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  101,
                  116,
                  116,
                  108,
                  101,
                  109,
                  101,
                  110,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "position",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  115,
                  105,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              }
            ]
          }
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "ownerToken",
          "writable": true
        },
        {
          "name": "vault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": []
    },
    {
      "name": "setCommitPolicy",
      "discriminator": [
        244,
        1,
        199,
        51,
        13,
        241,
        170,
        1
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "relations": [
            "orderBook"
          ]
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": [
        {
          "name": "maxFillsBeforeCommit",
          "type": "u32"
        },
        {
          "name": "commitIntervalSecs",
          "type": "i64"
        },
        {
          "name": "maxTurnoverBeforeCommit",
          "type": "u64"
        }
      ]
    },
    {
      "name": "setPaused",
      "discriminator": [
        91,
        60,
        125,
        192,
        176,
        225,
        166,
        218
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "writable": true
        }
      ],
      "args": [
        {
          "name": "paused",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setSchedule",
      "discriminator": [
        224,
        44,
        153,
        248,
        237,
        182,
        26,
        154
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "relations": [
            "scheduler"
          ]
        },
        {
          "name": "scheduler",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  99,
                  104,
                  101,
                  100,
                  117,
                  108,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": [
        {
          "name": "oracleIntervalSecs",
          "type": "i64"
        },
        {
          "name": "greeksIntervalSecs",
          "type": "i64"
        }
      ]
    },
    {
      "name": "settleExpiry",
      "discriminator": [
        75,
        119,
        150,
        43,
        240,
        9,
        203,
        127
      ],
      "accounts": [
        {
          "name": "caller",
          "signer": true
        },
        {
          "name": "market",
          "writable": true,
          "relations": [
            "settlement",
            "orderBook",
            "observations"
          ]
        },
        {
          "name": "settlement",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  101,
                  116,
                  116,
                  108,
                  101,
                  109,
                  101,
                  110,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "orderBook",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "observations",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  114,
                  97,
                  99,
                  108,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "undelegateBook",
      "discriminator": [
        122,
        145,
        114,
        28,
        40,
        87,
        180,
        254
      ],
      "accounts": [
        {
          "name": "payer",
          "writable": true,
          "signer": true
        },
        {
          "name": "orderBook",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  111,
                  111,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "order_book.market",
                "account": "orderBook"
              }
            ]
          }
        },
        {
          "name": "magicProgram",
          "address": "Magic11111111111111111111111111111111111111"
        },
        {
          "name": "magicContext",
          "writable": true,
          "address": "MagicContext1111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "undelegateMark",
      "discriminator": [
        1,
        142,
        144,
        173,
        49,
        115,
        233,
        153
      ],
      "accounts": [
        {
          "name": "payer",
          "writable": true,
          "signer": true
        },
        {
          "name": "mark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "mark.market",
                "account": "markState"
              }
            ]
          }
        },
        {
          "name": "magicProgram",
          "address": "Magic11111111111111111111111111111111111111"
        },
        {
          "name": "magicContext",
          "writable": true,
          "address": "MagicContext1111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "undelegatePosition",
      "discriminator": [
        161,
        150,
        147,
        126,
        236,
        24,
        115,
        164
      ],
      "accounts": [
        {
          "name": "payer",
          "writable": true,
          "signer": true
        },
        {
          "name": "position",
          "writable": true
        },
        {
          "name": "magicProgram",
          "address": "Magic11111111111111111111111111111111111111"
        },
        {
          "name": "magicContext",
          "writable": true,
          "address": "MagicContext1111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "updateGreeks",
      "discriminator": [
        18,
        169,
        52,
        151,
        61,
        189,
        235,
        254
      ],
      "accounts": [
        {
          "name": "cranker",
          "signer": true
        },
        {
          "name": "market",
          "relations": [
            "mark"
          ]
        },
        {
          "name": "mark",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        }
      ],
      "args": [
        {
          "name": "spot",
          "type": "u64"
        },
        {
          "name": "ivBps",
          "type": "u32"
        }
      ]
    },
    {
      "name": "updateMarket",
      "discriminator": [
        153,
        39,
        2,
        197,
        179,
        50,
        199,
        217
      ],
      "accounts": [
        {
          "name": "admin",
          "signer": true,
          "relations": [
            "market"
          ]
        },
        {
          "name": "market",
          "writable": true
        }
      ],
      "args": [
        {
          "name": "feeBps",
          "type": {
            "option": "u16"
          }
        },
        {
          "name": "twapWindow",
          "type": {
            "option": "i64"
          }
        },
        {
          "name": "oracleMaxConfidenceBps",
          "type": {
            "option": "u16"
          }
        },
        {
          "name": "oracle",
          "type": {
            "option": "pubkey"
          }
        }
      ]
    },
    {
      "name": "updatePortfolioMargin",
      "discriminator": [
        40,
        71,
        140,
        172,
        19,
        221,
        164,
        227
      ],
      "accounts": [
        {
          "name": "cranker",
          "docs": [
            "Permissionless: a keeper recomputes the netted requirement."
          ],
          "signer": true
        },
        {
          "name": "portfolio",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  114,
                  116,
                  102,
                  111,
                  108,
                  105,
                  111
                ]
              },
              {
                "kind": "account",
                "path": "portfolio.owner",
                "account": "portfolio"
              },
              {
                "kind": "account",
                "path": "portfolio.underlying",
                "account": "portfolio"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "withdraw",
      "discriminator": [
        183,
        18,
        70,
        156,
        148,
        109,
        161,
        34
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true,
          "relations": [
            "position"
          ]
        },
        {
          "name": "market",
          "relations": [
            "position"
          ]
        },
        {
          "name": "position",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  111,
                  115,
                  105,
                  116,
                  105,
                  111,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              }
            ]
          }
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "ownerToken",
          "writable": true
        },
        {
          "name": "vault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "write",
      "discriminator": [
        235,
        116,
        91,
        200,
        206,
        170,
        144,
        120
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true,
          "relations": [
            "position"
          ]
        },
        {
          "name": "market",
          "relations": [
            "position"
          ]
        },
        {
          "name": "position",
          "writable": true
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "writeMargin",
      "discriminator": [
        221,
        86,
        252,
        150,
        189,
        170,
        49,
        90
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true,
          "relations": [
            "position"
          ]
        },
        {
          "name": "market",
          "relations": [
            "mark",
            "position"
          ]
        },
        {
          "name": "mark",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107
                ]
              },
              {
                "kind": "account",
                "path": "market"
              }
            ]
          }
        },
        {
          "name": "position",
          "writable": true
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    }
  ],
  "accounts": [
    {
      "name": "markState",
      "discriminator": [
        52,
        100,
        199,
        74,
        108,
        217,
        236,
        64
      ]
    },
    {
      "name": "market",
      "discriminator": [
        219,
        190,
        213,
        55,
        0,
        227,
        198,
        154
      ]
    },
    {
      "name": "oracleObservations",
      "discriminator": [
        168,
        147,
        104,
        149,
        122,
        92,
        222,
        39
      ]
    },
    {
      "name": "orderBook",
      "discriminator": [
        55,
        230,
        125,
        218,
        149,
        39,
        65,
        248
      ]
    },
    {
      "name": "portfolio",
      "discriminator": [
        94,
        158,
        71,
        245,
        122,
        102,
        110,
        225
      ]
    },
    {
      "name": "position",
      "discriminator": [
        170,
        188,
        143,
        228,
        122,
        64,
        247,
        208
      ]
    },
    {
      "name": "scheduler",
      "discriminator": [
        29,
        187,
        155,
        231,
        202,
        70,
        184,
        71
      ]
    },
    {
      "name": "settlement",
      "discriminator": [
        55,
        11,
        219,
        33,
        36,
        136,
        40,
        182
      ]
    }
  ],
  "errors": [
    {
      "code": 6000,
      "name": "unauthorized",
      "msg": "Signer is not the authorized party"
    },
    {
      "code": 6001,
      "name": "marketPaused",
      "msg": "Market is paused"
    },
    {
      "code": 6002,
      "name": "marketExpired",
      "msg": "Market has expired"
    },
    {
      "code": 6003,
      "name": "marketNotExpired",
      "msg": "Market has not expired yet"
    },
    {
      "code": 6004,
      "name": "alreadySettled",
      "msg": "Market is already settled"
    },
    {
      "code": 6005,
      "name": "notSettled",
      "msg": "Market is not settled"
    },
    {
      "code": 6006,
      "name": "insufficientCollateral",
      "msg": "Insufficient free collateral"
    },
    {
      "code": 6007,
      "name": "capExceeded",
      "msg": "Operation exceeds a configured cap"
    },
    {
      "code": 6008,
      "name": "orderBookDelegated",
      "msg": "Order book is delegated to the ephemeral rollup"
    },
    {
      "code": 6009,
      "name": "orderBookNotDelegated",
      "msg": "Order book is not delegated"
    },
    {
      "code": 6010,
      "name": "oracleTooStale",
      "msg": "Oracle price is too stale for the settlement window"
    },
    {
      "code": 6011,
      "name": "oracleConfidenceTooLow",
      "msg": "Oracle confidence interval is too wide"
    },
    {
      "code": 6012,
      "name": "wrongCollateralMint",
      "msg": "Token account mint does not match the market collateral mint"
    },
    {
      "code": 6013,
      "name": "zeroAmount",
      "msg": "Amount must be non-zero"
    },
    {
      "code": 6014,
      "name": "zeroPrice",
      "msg": "Price must be non-zero"
    },
    {
      "code": 6015,
      "name": "invalidStrike",
      "msg": "Strike must be greater than zero"
    },
    {
      "code": 6016,
      "name": "invalidContractSize",
      "msg": "Contract size must be greater than zero"
    },
    {
      "code": 6017,
      "name": "invalidExpiry",
      "msg": "Expiry is too soon or in the past"
    },
    {
      "code": 6018,
      "name": "bookFull",
      "msg": "Order book side is full"
    },
    {
      "code": 6019,
      "name": "orderNotFound",
      "msg": "Order not found"
    },
    {
      "code": 6020,
      "name": "notOrderOwner",
      "msg": "Caller does not own this order"
    },
    {
      "code": 6021,
      "name": "insufficientShortCapacity",
      "msg": "Not enough uncommitted short capacity to cover the sell"
    },
    {
      "code": 6022,
      "name": "shortCommitted",
      "msg": "Cannot close a short that has already been matched against a long"
    },
    {
      "code": 6023,
      "name": "mathOverflow",
      "msg": "Arithmetic overflow"
    },
    {
      "code": 6024,
      "name": "invalidOracleOwner",
      "msg": "Oracle account is not owned by the Pyth receiver program"
    },
    {
      "code": 6025,
      "name": "wrongOracleFeed",
      "msg": "Oracle feed id does not match the market configuration"
    },
    {
      "code": 6026,
      "name": "positionMismatch",
      "msg": "Account passed for a position does not match its (market, owner)"
    },
    {
      "code": 6027,
      "name": "invalidFeeBps",
      "msg": "Fee basis points out of range (max 10000)"
    },
    {
      "code": 6028,
      "name": "notLiquidatable",
      "msg": "Position is above maintenance margin; not liquidatable"
    },
    {
      "code": 6029,
      "name": "commitLagExceeded",
      "msg": "Order book commit is too stale; commit to the base layer first"
    },
    {
      "code": 6030,
      "name": "noLiquidity",
      "msg": "No resting liquidity to fill the market order"
    },
    {
      "code": 6031,
      "name": "slippageExceeded",
      "msg": "Fill price is worse than the market order's slippage bound"
    },
    {
      "code": 6032,
      "name": "missingMakerAccount",
      "msg": "A resting order's maker position account was not supplied"
    },
    {
      "code": 6033,
      "name": "selfTrade",
      "msg": "Market order would match against the taker's own resting order"
    },
    {
      "code": 6034,
      "name": "invalidOrderType",
      "msg": "Order type is not valid for this instruction"
    },
    {
      "code": 6035,
      "name": "nothingDue",
      "msg": "No scheduled crank task is due yet"
    }
  ],
  "types": [
    {
      "name": "markState",
      "docs": [
        "Per-market mark price + greeks, recomputed by the crank (base layer or ER).",
        "Greeks are WAD (1e9); spot/mark are collateral base units (micro-USDC)."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "spot",
            "type": "u64"
          },
          {
            "name": "ivBps",
            "type": "u32"
          },
          {
            "name": "markPrice",
            "type": "u64"
          },
          {
            "name": "delta",
            "type": "i128"
          },
          {
            "name": "gamma",
            "type": "i128"
          },
          {
            "name": "vega",
            "type": "i128"
          },
          {
            "name": "theta",
            "type": "i128"
          },
          {
            "name": "lastUpdateSlot",
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "market",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "admin",
            "type": "pubkey"
          },
          {
            "name": "underlying",
            "type": "pubkey"
          },
          {
            "name": "collateralMint",
            "type": "pubkey"
          },
          {
            "name": "oracle",
            "type": "pubkey"
          },
          {
            "name": "oracleFeedId",
            "type": {
              "array": [
                "u8",
                32
              ]
            }
          },
          {
            "name": "strike",
            "type": "u64"
          },
          {
            "name": "expiryTs",
            "type": "i64"
          },
          {
            "name": "kind",
            "type": {
              "defined": {
                "name": "optionKind"
              }
            }
          },
          {
            "name": "paused",
            "type": "bool"
          },
          {
            "name": "contractSize",
            "type": "u64"
          },
          {
            "name": "twapWindow",
            "type": "i64"
          },
          {
            "name": "oracleMaxConfidenceBps",
            "type": "u16"
          },
          {
            "name": "feeBps",
            "type": "u16"
          },
          {
            "name": "liqShockBps",
            "docs": [
              "Spot shock (bps) applied both ways for SPAN-lite maintenance margin."
            ],
            "type": "u16"
          },
          {
            "name": "liqFeeBps",
            "docs": [
              "Keeper reward (bps of restored collateral) on liquidation."
            ],
            "type": "u16"
          },
          {
            "name": "openInterestLong",
            "type": "u64"
          },
          {
            "name": "openInterestShort",
            "type": "u64"
          },
          {
            "name": "createdTs",
            "type": "i64"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "obs",
      "docs": [
        "One oracle observation, prices in collateral base units (micro-USDC)."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "price",
            "type": "u64"
          },
          {
            "name": "conf",
            "type": "u64"
          },
          {
            "name": "publishTime",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "optionKind",
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "call"
          },
          {
            "name": "put"
          }
        ]
      }
    },
    {
      "name": "oracleObservations",
      "docs": [
        "Per-market ring buffer of oracle samples recorded by the crank, averaged",
        "into a settlement TWAP at expiry."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "head",
            "docs": [
              "Next write index into `samples` (ring)."
            ],
            "type": "u16"
          },
          {
            "name": "lastPublishTime",
            "docs": [
              "`publish_time` of the most recent recorded sample (dedupe guard)."
            ],
            "type": "i64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "samples",
            "type": {
              "vec": {
                "defined": {
                  "name": "obs"
                }
              }
            }
          }
        ]
      }
    },
    {
      "name": "order",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "clientOrderId",
            "type": "u64"
          },
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "price",
            "type": "u64"
          },
          {
            "name": "qty",
            "type": "u64"
          },
          {
            "name": "sequence",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "orderBook",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "expiryTs",
            "docs": [
              "Snapshot of `market.expiry_ts` so the ER hot path needs no Market read."
            ],
            "type": "i64"
          },
          {
            "name": "feeBps",
            "docs": [
              "Snapshot of `market.fee_bps`."
            ],
            "type": "u16"
          },
          {
            "name": "nextOrderId",
            "type": "u64"
          },
          {
            "name": "nextSequence",
            "type": "u64"
          },
          {
            "name": "fillsSinceLastCommit",
            "type": "u32"
          },
          {
            "name": "lastCommitSlot",
            "type": "u64"
          },
          {
            "name": "lastCommitTs",
            "docs": [
              "Wall-clock of the last commit, for the `commit_interval_secs` bound."
            ],
            "type": "i64"
          },
          {
            "name": "turnoverSinceLastCommit",
            "docs": [
              "Traded notional (premium) since the last commit; on-chain proxy for the",
              "\"PnL-change\" checkpoint trigger."
            ],
            "type": "u64"
          },
          {
            "name": "maxFillsBeforeCommit",
            "type": "u32"
          },
          {
            "name": "commitIntervalSecs",
            "type": "i64"
          },
          {
            "name": "maxTurnoverBeforeCommit",
            "type": "u64"
          },
          {
            "name": "openInterestLong",
            "type": "u64"
          },
          {
            "name": "openInterestShort",
            "type": "u64"
          },
          {
            "name": "protocolFees",
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "bids",
            "type": {
              "vec": {
                "defined": {
                  "name": "order"
                }
              }
            }
          },
          {
            "name": "asks",
            "type": {
              "vec": {
                "defined": {
                  "name": "order"
                }
              }
            }
          }
        ]
      }
    },
    {
      "name": "orderType",
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "limit"
          },
          {
            "name": "immediateOrCancel"
          },
          {
            "name": "postOnly"
          },
          {
            "name": "market"
          }
        ]
      }
    },
    {
      "name": "portfolio",
      "docs": [
        "Cross-series portfolio margin, one per (owner, underlying): a keeper nets",
        "greek exposure into one requirement. Greeks are WAD, contract-scaled."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "underlying",
            "type": "pubkey"
          },
          {
            "name": "netDelta",
            "type": "i128"
          },
          {
            "name": "netGamma",
            "type": "i128"
          },
          {
            "name": "netVega",
            "type": "i128"
          },
          {
            "name": "maintenance",
            "docs": [
              "Portfolio maintenance requirement in collateral base units (micro-USDC)."
            ],
            "type": "u64"
          },
          {
            "name": "legs",
            "docs": [
              "Number of series legs folded into the last recompute."
            ],
            "type": "u32"
          },
          {
            "name": "lastUpdateSlot",
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "position",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "collateral",
            "docs": [
              "Total vault claim attributable to this trader (deposits ± premiums)."
            ],
            "type": "u64"
          },
          {
            "name": "locked",
            "docs": [
              "Portion of `collateral` locked as short margin."
            ],
            "type": "u64"
          },
          {
            "name": "premiumReserved",
            "docs": [
              "Premium reserved by resting buy orders."
            ],
            "type": "u64"
          },
          {
            "name": "restingSell",
            "docs": [
              "Short capacity reserved by resting sell orders."
            ],
            "type": "u64"
          },
          {
            "name": "longSize",
            "type": "u64"
          },
          {
            "name": "shortSize",
            "type": "u64"
          },
          {
            "name": "committedShort",
            "docs": [
              "Short that has been matched against longs (sold)."
            ],
            "type": "u64"
          },
          {
            "name": "isMargin",
            "docs": [
              "True if any short was written on SPAN-lite margin (partial collateral)."
            ],
            "type": "bool"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "scheduler",
      "docs": [
        "On-chain crank schedule for a market: holds the cadence so the decision of",
        "what is due lives on-chain, not in the `crank_tick` caller."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "oracleIntervalSecs",
            "docs": [
              "Seconds between oracle TWAP samples (0 disables)."
            ],
            "type": "i64"
          },
          {
            "name": "greeksIntervalSecs",
            "docs": [
              "Seconds between Black-Scholes mark/greeks refreshes (0 disables)."
            ],
            "type": "i64"
          },
          {
            "name": "lastOracleTs",
            "type": "i64"
          },
          {
            "name": "lastGreeksTs",
            "type": "i64"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "settlement",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "finalMark",
            "type": "u64"
          },
          {
            "name": "payoutPerLong",
            "type": "u64"
          },
          {
            "name": "twapSampleCount",
            "type": "u16"
          },
          {
            "name": "settled",
            "type": "bool"
          },
          {
            "name": "settledTs",
            "type": "i64"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "side",
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "buy"
          },
          {
            "name": "sell"
          }
        ]
      }
    }
  ]
};
