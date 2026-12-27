// The processor's side of a gateware: the EFB with its SPI slave and the framing of Hantek's
// registers. Used by trial.v, first.v, second.v and third.v.
//
// The Wishbone addresses are constants, those of the SPI slave, 54 to 5d, and with DIVIDER the one of
// the divider of CLKOS, 07: the registers 70 to 75 of the EFB are its port to the flash, and nothing
// that comes over the SPI may choose an address. `xo2 trial`, `xo2 first`, `xo2 second` and `xo2 third`
// check which ones the design uses.
(* blackbox *)
module EFB(input WBCLKI, WBRSTI, WBCYCI, WBSTBI, WBWEI,
  input WBADRI0, WBADRI1, WBADRI2, WBADRI3, WBADRI4, WBADRI5, WBADRI6, WBADRI7,
  input WBDATI0, WBDATI1, WBDATI2, WBDATI3, WBDATI4, WBDATI5, WBDATI6, WBDATI7,
  output WBDATO0, WBDATO1, WBDATO2, WBDATO3, WBDATO4, WBDATO5, WBDATO6, WBDATO7,
  output WBACKO, input SPISCKI, SPIMOSII, SPISCSN, output SPIMISOO, SPIMISOEN);
endmodule

// The framing:
//   write: a8, register, 1 to 4 bytes; read: a0, register, a byte that is ignored, then the bytes;
//   read samples: a4, 01, address low, address high, 4 bytes that are ignored, then the samples;
//   write the wave table: 50, 00, then the table: `fills` tells of it, and the design counts the bytes;
//   with DIVIDER: c8, 07, the divider of CLKOS less one. The PLL has to have PLL_USE_WB ENABLED: its
//   port is on the EFB by fixed wires, which are not in the netlist. Only 3 to 63 are taken: below 3
//   CLKOS is faster than the 125 MHz that the design is made for, and above 63 too slow for what crosses
//   to it, see capture.v. After c8 no other register is taken, unlike in Hantek's design, which writes
//   any one of the EFB.
// The EFB takes SPITXDR as a byte starts, but for the high bit, which is out since the byte before,
// and sets TRDY then. So SPITXDR is written only while TRDY is set, in byte k for byte k + 1, and is
// full from then to the start of that byte: with a write in the pause between two bytes a 2C72 got
// each byte early and with a wrong high bit. RRDY comes first: byte k - 1 is known when byte k + 1 is
// written, so the register, byte 1, is in time for the first byte of the answer, byte 3.
// Each step below is a clock, with little logic between two flip-flops: the speed grade is -4.
//
// The SPI slave answers only after 80, its bit SPE, was written to register 55, and a design has to survive
// that its start goes wrong: after about one load in a hundred a 2C72 was silent until the next load.
//   - Nothing is asked of the EFB while `ready` is low, see `settled`.
//   - The address and the data stand still for a clock before the cycle begins.
//   - A cycle without an acknowledge for 32 clocks is given up, and 80 is written again.
//   - While the chip select is high register 55 is read in turn with the status, and written again only if
//     SPE is not set. A write to it may reset the SPI [G], so none is made without a need.
module spi_registers #(parameter DIVIDER = 0) (input clk, input cs,
  input ready,                     // the clock is good, on `clk`; high for good if nothing tells
  output reg [3:0] n,              // the bytes of the frame so far, 15 for more
  output reg [7:0] rx,             // the last byte
  output reg [7:0] register,
  output reg known,                // a register below 20
  output reg [6:0] at,             // the register and the place of the byte in it
  output reg put,                  // rx is a byte written to `at`
  output reg fetch,                // the frame reads samples
  output reg fills,                // the frame writes the wave table
  output idle,                     // the chip select is high, seen two clocks later
  output taken,                    // a clock for each byte: n is one more than its number, rx is the byte,
                                   // and `answer` is taken for the byte two after it
  input [7:0] answer);             // the byte to send, two clocks after n and register changed
  initial begin n = 0; rx = 0; register = 0; known = 0; at = 0; put = 0; fetch = 0; fills = 0; end

  // The Wishbone master of the EFB.
  reg cyc = 0, we = 0; reg [7:0] adr = 0, dout = 0; wire [7:0] din; wire ack;
  // Without `keep` yosys takes all of this out of a design whose registers reach no pad: it does not
  // know that the EFB drives MISO itself.
  (* keep *) EFB efb(.WBCLKI(clk), .WBRSTI(1'b0), .WBCYCI(cyc), .WBSTBI(cyc), .WBWEI(we),
    .WBADRI0(adr[0]), .WBADRI1(adr[1]), .WBADRI2(adr[2]), .WBADRI3(adr[3]), .WBADRI4(adr[4]), .WBADRI5(adr[5]), .WBADRI6(adr[6]), .WBADRI7(adr[7]),
    .WBDATI0(dout[0]), .WBDATI1(dout[1]), .WBDATI2(dout[2]), .WBDATI3(dout[3]), .WBDATI4(dout[4]), .WBDATI5(dout[5]), .WBDATI6(dout[6]), .WBDATI7(dout[7]),
    .WBDATO0(din[0]), .WBDATO1(din[1]), .WBDATO2(din[2]), .WBDATO3(din[3]), .WBDATO4(din[4]), .WBDATO5(din[5]), .WBDATO6(din[6]), .WBDATO7(din[7]),
    .WBACKO(ack), .SPISCSN(cs));

  // The chip select through a synchronizer: what Hantek's design leaves out.
  // A frame begins where it goes low. The end of a frame resets nothing: the last byte of a write
  // is still on its way through the EFB then.
  reg [2:0] css = 3'b111; always @(posedge clk) css <= {css[1:0], cs};
  wire begins = css[2] && !css[1];
  assign idle = css[1];

  localparam INIT = 0, POLL = 1, RX = 2, TAKE = 3, ADDRESS = 4, LOOK = 5, TX = 6, DIVIDE = 7;
  reg [2:0] state = INIT;
  reg gap = 1;                     // the clock before a cycle, in which its address and data change
  reg look = 0;                    // the next read in POLL is of register 55 and not of the status
  reg [4:0] waited = 0; reg over = 0;  // the clocks of this cycle, and that they are too many
  reg writes = 0, reads = 0;       // the command of the frame
  reg clocks = 0, divide = 0;      // the frame is c8, and rx is a divider to write
  reg [7:0] reply = 0;
  assign taken = state == LOOK;
  wire [1:0] place = n[1:0] - 2'd2;
  always @(posedge clk) begin
    gap <= 1; put <= 0;
    waited <= cyc ? waited + 5'd1 : 5'd0;
    over <= cyc && &waited;
    case (state)
      TAKE: begin                  // n: the number of this byte
        if (n == 0) begin writes <= rx == 8'ha8; reads <= rx == 8'ha0; fetch <= rx == 8'ha4; fills <= rx == 8'h50; clocks <= DIVIDER && rx == 8'hc8; end
        if (n == 1) begin register <= rx; known <= rx[7:5] == 0; end
        at <= {register[4:0], place};
        put <= writes && known && n >= 2 && n < 6;
        if (n != 15) n <= n + 1;
        state <= ADDRESS;
      end
      ADDRESS: begin               // n: one more
        if (!put) at <= {register[4:0], place};
        divide <= clocks && n == 3 && register == 8'h07 && rx[7:6] == 0 && (rx[5:2] != 0 || rx[1:0] == 3);
        state <= LOOK;
      end
      LOOK: begin
        reply <= answer;
        state <= divide ? DIVIDE : POLL;
      end
      default: if (!cyc) begin
        gap <= 0;
        if (!gap) cyc <= 1;
        else begin
          we <= state == INIT || state == TX || state == DIVIDE;
          case (state)
            INIT: begin adr <= 8'h55; dout <= 8'h80; end
            POLL: adr <= look ? 8'h55 : 8'h5a;
            RX:   adr <= 8'h5b;
            DIVIDE: begin adr <= 8'h07; dout <= rx; end
            default: begin adr <= 8'h59; dout <= (reads || fetch) && n >= 2 ? reply : 8'hff; end
          endcase
        end
      end else if (ack) begin
        cyc <= 0;
        look <= state == POLL && !look && idle;
        case (state)
          POLL: if (look) begin if (!din[7]) state <= INIT; end
            else if (din[3]) state <= RX; else if (din[4]) state <= TX;
          RX:   begin rx <= din; state <= TAKE; end
          default: state <= POLL;
        endcase
      end else if (over) begin cyc <= 0; state <= INIT; end
    endcase
    if (!ready) begin cyc <= 0; gap <= 1; state <= INIT; look <= 0; end
    if (begins) begin n <= 0; writes <= 0; reads <= 0; fetch <= 0; fills <= 0; clocks <= 0; end
  end
endmodule

// Tells when the clocks of the PLL are good: LOCK was high from one `tick` to the next, on a clock of the PLL
// itself. That one may be anything until LOCK is high, but until then each of these flip-flops has a 0 at its
// input that stands still, and takes nothing else at whatever edge. A clock of its own, the 25 MHz of the pad,
// would need one more global net, and nextpnr then finds worse places for the others.
// Once high, `ready` stays high: LOCK may go low for a while when `c8 07` changes the PLL [G], and the registers
// have to go on then.
module settled(input clk, input lock, input tick, output reg ready);
  initial ready = 0;
  reg [1:0] locked = 0; reg whole = 0;
  always @(posedge clk) begin
    locked <= {locked[0], lock};
    whole <= locked[1] && (whole || tick);
    ready <= ready || (locked[1] && whole && tick);
  end
endmodule
