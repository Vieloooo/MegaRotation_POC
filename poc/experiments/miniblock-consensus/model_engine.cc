// Healthy full-body protocol and max-min shared network event engine.
#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <iomanip>
#include <iostream>
#include <limits>
#include <queue>
#include <stdexcept>
#include <vector>

using Mask = std::uint64_t;
using Bytes = std::uint64_t;
constexpr double missing = -1;
constexpr double infinity = std::numeric_limits<double>::infinity();
constexpr double epsilon = 1e-6;  // ns, only for floating-point event ties
enum Kind {
    body, proposal, first, final_vote, notar_cert, first_cert, final_cert, request, reply,
    packet_kinds, seal, checked
};
constexpr const char* names[] = {
    "body", "proposal", "first", "final_vote", "notar_cert", "first_cert", "final_cert",
    "request", "reply",
};

struct Node {
    double metadata = missing, body_at = missing;
    double verify_start = missing, validated = missing, complete = missing;
    double first_at = missing, final_at = missing, delivered = missing;
    double proof_at[3] = {missing, missing, missing};
    Mask first_votes = 0, final_votes = 0, certificates[3] = {};
    Mask decision_signers = 0;
    int decision_view = 0;
    Kind decision_kind = final_cert;
    bool requested = false;
};

struct Group {
    int leader;
    Bytes payload;
    std::vector<Node> nodes;
    double sealed = missing, release = missing, proposed = missing;
};

struct Message {
    Kind kind;
    int index, sender, receiver;
    Mask signers = 0;
};

struct Event {
    double at;
    std::uint64_t order;
    Message message;
    bool operator<(const Event& other) const {
        if (at != other.at) return at > other.at;
        return order > other.order;
    }
};

struct Flow {
    Message message;
    double left, rate, queued;
    Bytes bytes;
};

struct Packet {
    Message message;
    double queued, transferred, received;
    Bytes bytes;
};

void require(bool condition, const char* message) {
    if (!condition) throw std::runtime_error(message);
}

int varint_size(unsigned value) {
    return std::max(1, (static_cast<int>(std::bit_width(value)) + 6) / 7);
}

struct Model {
    int n, ordinary_quorum, fast_quorum, k, warmup;
    bool kudzu, open, trace, repair;
    double rate, verification, interval;
    std::uint64_t seed;
    double now = 0;
    std::uint64_t order = 0;
    std::vector<double> delays, cpu_free;
    std::vector<int> delivered_through;
    std::vector<Group> groups;
    std::priority_queue<Event> events;
    std::vector<Flow> flows;
    std::vector<Packet> packets;
    Bytes counts[packet_kinds] = {}, traffic[packet_kinds] = {};
    std::size_t peak_flows = 0;
    bool changed = false;

    Model() {
        int total;
        std::cin >> n >> ordinary_quorum >> fast_quorum >> k >> warmup >> total
                 >> kudzu >> open >> trace >> repair >> rate >> verification >> interval >> seed;
        require(std::cin.good() && n >= 1 && n <= 63 && total > 0, "invalid model arguments");
        delays.resize(n * n);
        cpu_free.assign(n, 0);
        delivered_through.assign(n, -1);
        for (double& delay : delays) std::cin >> delay;
        for (int i = 0; i < total; ++i) {
            Bytes payload;
            std::cin >> payload;
            groups.push_back({(i + 1) % n, payload, std::vector<Node>(n)});
            if (open) schedule((static_cast<double>(i + 1) * k - 1) * interval, {seal, i, 0, 0});
        }
        require(!std::cin.fail(), "incomplete model arguments");
    }

    Bytes wire_size(Kind kind, int i) const {
        constexpr Bytes transport = 29;
        constexpr Bytes canonical = 80;
        const Bytes bitmap_bytes = 8 + (n + 7) / 8;
        if (kudzu) {
            // Full Kudzu frames at n=15: 1,218 / 162 / 211 / 163 / 173
            // bytes for Body(1 KiB payload), Proposal, First, Final and Certificate.
            switch (kind) {
                case body: return transport + 114 + canonical + groups[i].payload;
                case proposal: return transport + 162;
                case first: return transport + 211;
                case final_vote: return transport + 163;
                default: return transport + 115 + bitmap_bytes + 48;
            }
        }
        if (kind == body || kind == reply) return transport + 33 + canonical + groups[i].payload;
        if (kind == request) return transport + 33;
        // Kind byte, round (epoch zero and view), parent view and 32B digest.
        const Bytes subject = 1 + 1 + varint_size(i + 1) + varint_size(i) + 32;
        if (kind == first || kind == final_vote) return transport + subject + 1 + 48;
        return transport + subject + bitmap_bytes + 48;
    }

    void schedule(double at, Message message) { events.push({at, order++, message}); }

    void send(Message message) {
        Bytes bytes = wire_size(message.kind, message.index);
        flows.push_back({message, static_cast<double>(bytes), 0, now, bytes});
        if (message.index >= warmup) {
            ++counts[message.kind];
            traffic[message.kind] += bytes;
        }
        changed = true;
    }

    void broadcast(Kind kind, int i, int p, Mask signers = 0) {
        for (int peer = 0; peer < n; ++peer) {
            if (peer != p) send({kind, i, p, peer, signers});
        }
    }

    bool has_parent(int i, int p) const { return i == 0 || groups[i - 1].nodes[p].complete >= 0; }

    void start(int i) {
        Group& g = groups[i];
        if (g.release >= 0 || (open && g.sealed < 0) || !has_parent(i, g.leader)) return;
        g.release = now;
        if (!open) g.sealed = now;
        g.nodes[g.leader].body_at = now;
        progress(i, g.leader);
    }

    void missing_body(int i, int p) {
        Node& node = groups[i].nodes[p];
        if (!repair || node.requested || node.body_at >= 0) return;
        if (node.metadata < 0 && !node.certificates[0] && !node.certificates[2]) return;
        // SplitMix64 supplies the deterministic per-group pseudo-hash peer.
        std::uint64_t mix = seed + (i + 1) * 0x9e3779b97f4a7c15ULL;
        mix = (mix ^ (mix >> 30)) * 0xbf58476d1ce4e5b9ULL;
        mix = (mix ^ (mix >> 27)) * 0x94d049bb133111ebULL;
        int peer = (mix ^ (mix >> 31)) % n;
        if (peer == p) peer = (peer + 1) % n;
        node.requested = true;
        send({request, i, p, peer});
    }

    void accept_proof(Kind kind, int i, int p, Mask signers) {
        Node& node = groups[i].nodes[p];
        const int offset = kind - notar_cert;
        if (node.certificates[offset]) return;
        require(std::popcount(signers) >= (kind == first_cert ? fast_quorum : ordinary_quorum),
                "too few distinct certificate signers");
        node.certificates[offset] = signers;
        node.proof_at[offset] = now;
        broadcast(kind, i, p, signers);
    }

    void accept_vote(Kind kind, int i, int p, int voter) {
        Node& node = groups[i].nodes[p];
        Node& origin = groups[i].nodes[voter];
        require(origin.validated >= 0 && has_parent(i, voter), "vote without validated local data");
        if (kind == final_vote) {
            require(origin.complete >= 0, "final vote before local completion");
            node.final_votes |= Mask{1} << voter;
            if (std::popcount(node.final_votes) >= ordinary_quorum) {
                accept_proof(final_cert, i, p, node.final_votes);
            }
        } else {
            node.first_votes |= Mask{1} << voter;
            // The full Kudzu First frame carries both shares. Simplex has one notarize share.
            if (kudzu && std::popcount(node.first_votes) >= fast_quorum) {
                accept_proof(first_cert, i, p, node.first_votes);
            }
            if (std::popcount(node.first_votes) >= ordinary_quorum) {
                accept_proof(notar_cert, i, p, node.first_votes);
            }
        }
    }

    void vote(Kind kind, int i, int p) {
        Node& node = groups[i].nodes[p];
        (kind == first ? node.first_at : node.final_at) = now;
        broadcast(kind, i, p);
        accept_vote(kind, i, p, p);
    }

    void deliver(int i, int p, Kind proof) {
        for (int ancestor = delivered_through[p] + 1; ancestor <= i; ++ancestor) {
            Node& node = groups[ancestor].nodes[p];
            require(node.complete >= 0 && node.validated >= 0, "delivery without validated data");
            node.delivered = now;
            node.decision_view = i + 1;
            node.decision_kind = proof;
            node.decision_signers = groups[i].nodes[p].certificates[proof - notar_cert];
        }
        delivered_through[p] = std::max(delivered_through[p], i);
    }

    void progress(int i, int p) {
        Group& g = groups[i];
        Node& node = g.nodes[p];
        if (!has_parent(i, p)) return;
        if (node.validated < 0) {
            if (node.body_at >= 0 && node.verify_start < 0) {
                node.verify_start = std::max(now, cpu_free[p]);
                cpu_free[p] = node.verify_start + k * verification;
                schedule(cpu_free[p], {checked, i, p, p});
            } else {
                missing_body(i, p);
            }
            return;
        }
        if (node.complete < 0 && (node.certificates[0] || (!kudzu && node.certificates[2]))) {
            node.complete = now;
            // Kudzu emits Final even if the First proof is already known. Simplex skips a
            // redundant finalize vote upon an existing finalization.
            if (kudzu || !node.certificates[2]) vote(final_vote, i, p);
            if (i + 1 < static_cast<int>(groups.size())) {
                if (groups[i + 1].leader == p) start(i + 1);
                progress(i + 1, p);
            }
        } else if (node.complete < 0 && node.first_at < 0 && node.metadata >= 0) {
            vote(first, i, p);
            // The local vote may itself have formed a notarization.
            if (node.certificates[0]) progress(i, p);
        }
        if (node.complete >= 0 && node.delivered < 0) {
            if (node.certificates[1]) deliver(i, p, first_cert);
            else if (node.certificates[2]) deliver(i, p, final_cert);
        }
    }

    void handle(Message m) {
        Group& g = groups[m.index];
        Node& node = g.nodes[m.receiver];
        switch (m.kind) {
            case seal:
                g.sealed = now;
                start(m.index);
                return;
            case checked:
                node.validated = now;
                if (m.receiver == g.leader) {
                    require(g.sealed >= 0 && g.sealed <= now && g.proposed < 0,
                            "proposal before batch seal or duplicate");
                    g.proposed = now;
                    node.metadata = now;
                    if (kudzu) broadcast(proposal, m.index, m.receiver);
                    broadcast(body, m.index, m.receiver);
                }
                break;
            case body:
            case reply:
                if (node.body_at < 0) node.body_at = now;
                break;
            case proposal:
                node.metadata = now;
                break;
            case first:
                if (!kudzu && m.sender == g.leader) node.metadata = now;
                [[fallthrough]];
            case final_vote:
                accept_vote(m.kind, m.index, m.receiver, m.sender);
                break;
            case notar_cert:
            case first_cert:
            case final_cert:
                accept_proof(m.kind, m.index, m.receiver, m.signers);
                break;
            case request:
                if (node.body_at >= 0 && (m.receiver != g.leader || g.proposed >= 0)) {
                    send({reply, m.index, m.receiver, m.sender});
                }
                return;
            default: throw std::runtime_error("unexpected event");
        }
        progress(m.index, m.receiver);
    }

    void allocate() {
        int members[126] = {};
        double available[126];
        std::fill_n(available, 2 * n, 1.0);
        for (Flow& flow : flows) {
            flow.rate = 0;
            ++members[flow.message.sender];
            ++members[n + flow.message.receiver];
        }
        std::size_t pending = flows.size();
        while (pending > 0) {
            double share = infinity;
            for (int r = 0; r < 2 * n; ++r) {
                if (members[r]) share = std::min(share, available[r] / members[r]);
            }
            bool limiting[126] = {};
            for (int r = 0; r < 2 * n; ++r) {
                limiting[r] = members[r] && available[r] / members[r] <= share + 1e-13;
            }
            require(share > 0 && std::isfinite(share), "invalid network allocation");
            for (Flow& flow : flows) {
                int out = flow.message.sender;
                int in = n + flow.message.receiver;
                if (flow.rate > 0 || (!limiting[out] && !limiting[in])) continue;
                flow.rate = rate * share;
                --pending;
                --members[out];
                --members[in];
                available[out] -= share;
                available[in] -= share;
            }
        }
        peak_flows = std::max(peak_flows, flows.size());
        changed = false;
    }

    void run() {
        if (!open) start(0);
        while (!events.empty() || !flows.empty()) {
            while (!events.empty() && events.top().at <= now) {
                Message event = events.top().message;
                events.pop();
                handle(event);
            }
            if (changed) allocate();
            if (events.empty() && flows.empty()) break;
            double dt = events.empty() ? infinity : events.top().at - now;
            for (const Flow& flow : flows) dt = std::min(dt, flow.left / flow.rate);
            double end = now + dt;
            if (!events.empty() && events.top().at <= end + epsilon) end = events.top().at;
            // Advance transfers only, then propagate completed frames independently of bandwidth.
            std::size_t remaining = 0;
            for (Flow flow : flows) {
                if (flow.left / flow.rate > dt + epsilon) {
                    flow.left -= flow.rate * dt;
                    flows[remaining++] = flow;
                    continue;
                }
                const Message& m = flow.message;
                double received = end + delays[m.sender * n + m.receiver];
                schedule(received, m);
                if (trace) packets.push_back({m, flow.queued, end, received, flow.bytes});
                changed = true;
            }
            flows.resize(remaining);
            now = end;
        }
        for (int view : delivered_through) {
            require(view + 1 == static_cast<int>(groups.size()), "healthy scenario failed to deliver");
        }
    }

    void output() const {
        std::cout << std::setprecision(17) << "{\"groups\":[";
        for (std::size_t i = 0; i < groups.size(); ++i) {
            if (i) std::cout << ',';
            const Group& g = groups[i];
            double all = 0, first_done = infinity, all_complete = 0;
            int fast = 0, ordinary = 0, inherited = 0;
            for (const Node& node : g.nodes) {
                all = std::max(all, node.delivered);
                all_complete = std::max(all_complete, node.complete);
                first_done = std::min(first_done, node.delivered);
                if (node.decision_view != static_cast<int>(i + 1)) ++inherited;
                else if (node.decision_kind == first_cert) ++fast;
                else ++ordinary;
            }
            std::cout << "{\"view\":" << i + 1 << ",\"leader\":" << g.leader
                      << ",\"payload_bytes\":" << g.payload << ",\"canonical_bytes\":" << g.payload + 80
                      << ",\"seal_ns\":" << g.sealed << ",\"release_ns\":" << g.release
                      << ",\"proposal_ns\":" << g.proposed << ",\"all_delivery_ns\":" << all
                      << ",\"first_delivery_ns\":" << first_done << ",\"all_complete_ns\":" << all_complete
                      << ",\"fast_nodes\":" << fast << ",\"ordinary_nodes\":" << ordinary
                      << ",\"implicit_nodes\":" << inherited;
            if (trace) {
                std::cout << ",\"nodes\":[";
                for (int p = 0; p < n; ++p) {
                    if (p) std::cout << ',';
                    const Node& s = g.nodes[p];
                    std::cout << "{\"metadata_ns\":" << s.metadata << ",\"body_ns\":" << s.body_at
                              << ",\"verify_start_ns\":" << s.verify_start << ",\"validated_ns\":" << s.validated
                              << ",\"complete_ns\":" << s.complete << ",\"first_vote_ns\":" << s.first_at
                              << ",\"final_vote_ns\":" << s.final_at << ",\"notar_cert_ns\":" << s.proof_at[0]
                              << ",\"first_cert_ns\":" << s.proof_at[1] << ",\"final_cert_ns\":" << s.proof_at[2]
                              << ",\"notar_signers\":" << s.certificates[0] << ",\"first_signers\":" << s.certificates[1]
                              << ",\"final_signers\":" << s.certificates[2] << ",\"delivery_ns\":" << s.delivered
                              << ",\"decision_view\":" << s.decision_view << ",\"decision_signers\":" << s.decision_signers
                              << ",\"decision_kind\":\"" << names[s.decision_kind] << "\"}";
                }
                std::cout << ']';
            }
            std::cout << '}';
        }
        std::cout << "],\"network\":{\"peak_active_flows\":" << peak_flows << ",\"copies\":{";
        for (int kind = 0; kind < packet_kinds; ++kind) {
            if (kind) std::cout << ',';
            std::cout << '\"' << names[kind] << "\":" << counts[kind];
        }
        std::cout << "},\"wire_bytes\":{";
        for (int kind = 0; kind < packet_kinds; ++kind) {
            if (kind) std::cout << ',';
            std::cout << '\"' << names[kind] << "\":" << traffic[kind];
        }
        std::cout << "}}";
        if (trace) {
            std::cout << ",\"packets\":[";
            bool first_packet = true;
            for (const Packet& packet : packets) {
                if (!first_packet) std::cout << ',';
                first_packet = false;
                const Message& m = packet.message;
                std::cout << "[\"" << names[m.kind] << "\"," << m.index + 1 << ',' << m.sender
                          << ',' << m.receiver << ',' << packet.bytes << ',' << packet.queued << ','
                          << packet.transferred << ',' << packet.received << ',' << m.signers << ']';
            }
            std::cout << ']';
        }
        std::cout << "}\n";
    }
};

int main() {
    try {
        Model model;
        model.run();
        model.output();
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
