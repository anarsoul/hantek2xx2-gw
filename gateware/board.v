// What third.v sends to the board when a register is written: the bytes of the input stages, registers 00
// and 01, the offsets, registers 0a and 0c, and the test signal, register 18.

// The input stages. A frame is as Hantek's, bit 7 first, 128 ns a bit, valid at the rising clock, the clock
// low when the select goes up, and goes to a stage after each write of its register. Clock and data go
// only to the stage that is meant.
//
// Until the first write of its register a stage gets SAFE every 131 us, as from first.v, see there: while the
// FPGA has no design these pads float, and the PLL is not locked at once. After it there is no frame
// without a write but one, so nothing moves on these pads during a capture.
//
// Bits 0 and 3 are the coils of a relay, made for pulses of 50 ms, and it is the firmware that ends a pulse.
// If it does not, because it hangs or its write is lost, this does: 95 to 97 periods of 1.05 ms, 100 to
// 102 ms, after the first write with a coil the stage gets its byte once more without them. A coil written
// again and again does not make it longer, and none is sent until a byte without a coil has been
// written. A byte with both of them, which the firmware never sends, goes out with neither.
module stages(input clk, input [12:0] t, input beats,  // the time, and every 65536 clocks of it
  input [1:0] wrote, input [7:0] word,
  output reg [1:0] sel, output reg [1:0] sck, output reg [1:0] sda);
  initial begin sel = 2'b11; sck = 0; sda = 0; end
  localparam [7:0] SAFE = 8'hf0;       // DC and GND

  reg again = 0; always @(posedge clk) again <= t == 13'd128;

  // A stage whose byte is to be sent, and the one that is sent now.
  reg [1:0] due = 0;
  reg busy = 0, which = 0; reg [6:0] f = 0; reg [7:0] out = 0;
  wire go = !busy && due != 0;
  wire next = !due[0];

  wire [15:0] bytes;
  genvar n;
  generate for (n = 0; n < 2; n = n + 1) begin : stage
    reg [7:0] value = SAFE; reg written = 0;
    reg [6:0] held = 0;                // periods with a coil, up to 96
    wire over = held[6] && held[5];
    reg was_over = 0;
    wire dry = over || (value[0] && value[3]);
    assign bytes[8 * n +: 8] = {value[7:4], value[3] && !dry, value[2:1], value[0] && !dry};
    always @(posedge clk) begin
      if (wrote[n]) begin value <= word; written <= 1; end
      if (!value[0] && !value[3]) held <= 0;
      else if (beats && !over) held <= held + 7'd1;
      was_over <= over;
      // A write while a frame is on its way makes another one.
      if (wrote[n] || (again && !written) || (over && !was_over)) due[n] <= 1;
      else if (go && next == n) due[n] <= 0;
    end
  end endgenerate

  // 8 bits of 8 clocks, 4 clocks until the select goes up, and 4 before the next frame.
  wire low = busy && !(f[6] && (f[3] || f[2]));
  wire bits = busy && !f[6];
  always @(posedge clk) begin
    if (go) begin busy <= 1; which <= next; f <= 0; out <= next ? bytes[15:8] : bytes[7:0]; end
    else if (busy) begin
      f <= f + 7'd1;
      if (f[2:0] == 7) out <= {out[6:0], 1'b0};
      if (f[6] && f[3]) busy <= 0;
    end
    sel <= ~{low && which, low && !which};
    sck <= {bits && which, bits && !which} & {2{f[2]}};
    sda <= {bits && which, bits && !which} & {2{out[7]}};
  end
endmodule

// What goes to 250 MHz: `load` tells for one clock that `word` is a new value of one of the registers, 0a, 0c
// and 18 from bit 0 on. `sent` changes when a register has been written, `number` and `word` stand still from
// before that until the next write 1.3 us later, and the value is taken some 30 ns after `sent`.
module arrive(input clk250, input sent, input [4:0] number, output reg [2:0] load);
  initial load = 0;
  reg [2:0] sync = 0, is = 0; reg came = 0;
  always @(posedge clk250) begin
    sync <= {sync[1:0], sent};
    came <= sync[2] ^ sync[1];
    is <= {number == 5'h18, number == 5'h0c, number == 5'h0a};
    load <= is & {3{came}};
  end
endmodule

// The offsets, as Hantek's: a pulse train of 250 MHz / 65536, 3815 Hz, for each channel, low for the value
// plus one clocks and high for the rest. In the middle until the first write.
//
// There is one LUT between two flip-flops: the count and the comparison go a bit at a time, the lowest first,
// bit k of them k clocks after bit 0. An output is high while the count is above the value, and not from the
// clock on in which they are equal: so a new value can come at any time, and the period in which it comes is
// low for a time between those of the old and the new one, or as long as one of them. For the 16 clocks after
// it, 64 ns, the bits may be of both.
module offsets(input clk250, input [1:0] load, input [15:0] word, output reg [1:0] pwm);
  initial pwm = 0;
  localparam [15:0] MIDDLE = 16'h7fff;
  wire [16:0] up; assign up[0] = 1'b1;
  genvar k, n;
  generate for (k = 0; k < 16; k = k + 1) begin : count
    reg m = 0, c = 0;
    always @(posedge clk250) begin m <= m ^ up[k]; c <= m & up[k]; end
    assign up[k + 1] = c;
  end endgenerate

  generate for (n = 0; n < 2; n = n + 1) begin : channel
    reg [15:0] value = MIDDLE;
    reg first = 0, second = 0;     // a byte each, for a short way to the flip-flops
    always @(posedge clk250) begin
      first <= load[n]; second <= first;
      if (first) value[7:0] <= word[7:0];
      if (second) value[15:8] <= word[15:8];
    end
    wire [16:0] above; assign above[0] = 1'b0;  // the count is above the value, by the bits below k
    for (k = 0; k < 16; k = k + 1) begin : part
      reg h = 0;
      always @(posedge clk250) h <= value[k] ? count[k].m & above[k] : count[k].m | above[k];
      assign above[k + 1] = h;
    end
    always @(posedge clk250) pwm[n] <= above[16];
  end endgenerate
endmodule

// The test signal, a square wave: the top bit of a phase of 32 bits, to which the word of register 18 is
// added every 4 ns, so the frequency is that word times 250 MHz / 2^32. Low until the first write.
//
// The phase is that of trial.v, one LUT between two flip-flops: bit k is k clocks behind bit 0. The bits of
// a new word are taken a byte at a time, a clock after each other, and not bit k after k clocks, which would
// need 28 flip-flops more: so the phase jumps when the frequency changes, and one half of a period has
// another length. The same word written again changes nothing.
module square(input clk250, input load, input [31:0] word, output out);
  reg [3:0] take = 0;              // a byte of the word each
  always @(posedge clk250) take <= {take[2:0], load};
  wire [32:0] carry; assign carry[0] = 1'b0;
  genvar k;
  generate for (k = 0; k < 32; k = k + 1) begin : phase
    reg s = 0, p = 0, c = 0;
    always @(posedge clk250) begin
      if (take[k / 8]) s <= word[k];
      p <= p ^ s ^ carry[k];
      c <= (p & s) | (p & carry[k]) | (s & carry[k]);
    end
    assign carry[k + 1] = c;
  end endgenerate
  assign out = phase[31].p;
endmodule
