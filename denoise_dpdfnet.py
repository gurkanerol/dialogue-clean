import argparse

from dpdfnet.api import enhance_file


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('input')
    ap.add_argument('output')
    ap.add_argument('--model', default='dpdfnet8_48khz_hr')
    ap.add_argument('--attn-limit-db', type=float, default=-1.0,
                    help='Attenuation limit in dB; -1 or 0 means unlimited (full cleaning)')
    args = ap.parse_args()

    attn = None if args.attn_limit_db <= 0 else float(args.attn_limit_db)
    enhance_file(args.input, args.output, model=args.model, attn_limit_db=attn)
    print('OK')


if __name__ == '__main__':
    main()
