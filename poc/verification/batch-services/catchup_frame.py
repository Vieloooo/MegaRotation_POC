"""Independent closed-frame decoding for catch-up suite evidence."""

import independent_codec as independent

MAX_V1_PAYLOAD = 47_175
MAX_PAYLOAD = 1_048_576
U64 = 2**64 - 1


def decode(payload):
    def require(ok, message):
        if not ok:
            raise ValueError(message)
    require(len(payload) >= 31, 'payload bound')
    require(payload[:4] == b'P0B1', 'magic')
    version = int.from_bytes(payload[4:6], 'big')
    require(version in (1, 2), 'version')
    max_payload = MAX_V1_PAYLOAD if version == 1 else MAX_PAYLOAD
    require(len(payload) <= max_payload, 'payload bound')
    require(payload[22:24] == b'\x00\x00', 'frame number')
    size = int.from_bytes(payload[24:28], 'big')
    require(len(payload) == 29 + size, 'data length')
    require(payload[-1] == 1, 'complete frame')
    data = payload[28:-1]
    require(payload[6:22] == independent.keccak256(data)[:16], 'channel id')
    offset = 0
    def take(n):
        nonlocal offset
        require(offset + n <= len(data), 'truncated record')
        raw = data[offset:offset+n]
        offset += n
        return raw
    def num(n):
        return int.from_bytes(take(n), 'big')
    count = num(2)
    require(version != 2 or count >= 3, 'version')
    require(count in (1, 2) if version == 1 else count <= 256, 'record count')
    records = []
    for _ in range(count):
        height, origin, tx_count = num(8), num(8), num(4)
        require(tx_count <= 1024, 'transaction count')
        if records:
            require(records[-1]['height'] < U64 and height == records[-1]['height'] + 1, 'continuity')
        transactions = []
        for _ in range(tx_count):
            length = num(4)
            require(length == 19, 'transaction length')
            raw = take(length)
            require(raw[0] == 1, 'ordinary transfer opcode')
            transactions.append(raw)
        records.append({'height': height, 'origin': origin, 'transactions': transactions})
    require(offset == len(data), 'trailing data')
    return records
